<script lang="ts">
  import { tagger, type TaggerItem } from "../../stores/tagger.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { gallery } from "../../stores/gallery.svelte.js";
  import { formatTagName, type ProcessedTag, type TagCategory } from "../../utils/taggerFormat.js";
  import { openExternalUrl } from "../../utils/openExternal.js";
  import { portal } from "../../utils/portal.js";
  import InterrogateDescribe from "../generation/InterrogateDescribe.svelte";

  interface Props {
    item: TaggerItem;
    onSendToPrompt: (text: string, target: "positive" | "negative", append: boolean) => void;
    onDescribeApplied: () => void;
  }

  let { item, onSendToPrompt, onDescribeApplied }: Props = $props();

  let copied = $state(false);
  let savingPng = $state(false);
  let hoveredArtist = $state<{
    name: string;
    url: string | null;
    loading: boolean;
    x: number;
    y: number;
  } | null>(null);

  const settings = $derived(tagger.formatSettings);
  const processedTags = $derived(tagger.processedTagsFor(item));
  const formattedPrompt = $derived(tagger.formattedStringFor(item));

  const CATEGORY_GROUPS: Array<{
    key: Exclude<TagCategory, "rating">;
    labelKey: string;
    badgeClass: string;
    barClass: string;
  }> = [
    {
      key: "character",
      labelKey: "tagger.cat.character",
      badgeClass: "border-indigo-500/40 bg-indigo-500/15 text-indigo-200",
      barClass: "bg-indigo-500/25",
    },
    {
      key: "artist",
      labelKey: "tagger.cat.artist",
      badgeClass: "border-purple-500/40 bg-purple-500/15 text-purple-200",
      barClass: "bg-purple-500/25",
    },
    {
      key: "copyright",
      labelKey: "tagger.cat.copyright",
      badgeClass: "border-fuchsia-500/40 bg-fuchsia-500/15 text-fuchsia-200",
      barClass: "bg-fuchsia-500/25",
    },
    {
      key: "meta",
      labelKey: "tagger.cat.meta",
      badgeClass: "border-amber-500/40 bg-amber-500/15 text-amber-200",
      barClass: "bg-amber-500/25",
    },
    {
      key: "general",
      labelKey: "tagger.cat.general",
      badgeClass: "border-neutral-600/70 bg-neutral-800/80 text-neutral-200",
      barClass: "bg-neutral-500/20",
    },
  ];

  // Raw tags passing category threshold + blacklist (keeping toggled-off tags visible as muted).
  function rawCategoryTags(cat: Exclude<TagCategory, "rating">) {
    if (!item.result) return [];
    const map = {
      character: item.result.character_tags,
      artist: item.result.artist_tags,
      copyright: item.result.copyright_tags,
      meta: item.result.meta_tags ?? [],
      general: item.result.general_tags,
    }[cat];
    const threshold = tagger.thresholds[cat];
    return (map ?? []).filter((t) => t.confidence >= threshold);
  }

  function isIncluded(tagName: string): boolean {
    return processedTags.some((p: ProcessedTag) => p.name === tagName);
  }

  function ratingClass(name: string): string {
    if (name.includes("general") || name.includes("safe")) return "bg-emerald-600/25 border-emerald-500/50 text-emerald-200";
    if (name.includes("sensitive")) return "bg-amber-600/25 border-amber-500/50 text-amber-200";
    if (name.includes("questionable")) return "bg-orange-600/25 border-orange-500/50 text-orange-200";
    if (name.includes("explicit")) return "bg-red-600/25 border-red-500/50 text-red-200";
    return "bg-neutral-800 border-neutral-700 text-neutral-300";
  }

  async function copyText(text: string) {
    if (!text) return;
    if (navigator.clipboard?.writeText) {
      try {
        await navigator.clipboard.writeText(text);
        copied = true;
        setTimeout(() => { copied = false; }, 1500);
        return;
      } catch { /* fallback below */ }
    }
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.className = "fixed opacity-0 pointer-events-none";
    document.body.appendChild(ta);
    ta.select();
    document.execCommand("copy");
    document.body.removeChild(ta);
    copied = true;
    setTimeout(() => { copied = false; }, 1500);
  }

  async function handleSavePng() {
    if (!formattedPrompt || savingPng) return;
    savingPng = true;
    try {
      await tagger.downloadPngWithTags(item, formattedPrompt);
    } catch (e) {
      gallery.showToast(e instanceof Error ? e.message : String(e), "error");
    } finally {
      savingPng = false;
    }
  }

  async function onArtistHover(name: string, e: MouseEvent) {
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const x = Math.min(rect.right + 10, window.innerWidth - 220);
    const y = Math.min(Math.max(12, rect.top - 40), window.innerHeight - 240);
    hoveredArtist = { name, url: null, loading: true, x, y };
    const url = await tagger.fetchArtistPreview(name);
    if (hoveredArtist?.name === name) {
      hoveredArtist = { name, url, loading: false, x, y };
    }
  }

  function addArtistToWhitelist(name: string) {
    const current = tagger.whitelist.split(",").map((s) => s.trim()).filter(Boolean);
    if (!current.includes(name)) {
      tagger.whitelist = [...current, name].join(", ");
      tagger.savePrefs();
    }
  }

  function booruArtistUrl(name: string): string {
    const host = tagger.useSafebooru ? "https://safebooru.donmai.us" : "https://danbooru.donmai.us";
    return `${host}/artists/show_or_new?name=${encodeURIComponent(name)}`;
  }

  const hostKey = $derived(tagger.useSafebooru ? "safebooru" : "danbooru");
</script>

<div class="space-y-4">
  {#if item.result}
    <!-- Output prompt card -->
    <div class="rounded-2xl border border-neutral-800 bg-neutral-900/90 p-3.5 space-y-2.5">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <span class="text-xs font-semibold uppercase tracking-wider text-neutral-300">
            {locale.t("tagger.output_tags")}
          </span>
          <span class="rounded-full bg-neutral-800 px-2 py-0.5 text-[10px] font-medium text-neutral-400">
            {processedTags.length}
          </span>
        </div>
        <div class="flex flex-wrap items-center gap-1.5">
          <button
            type="button"
            onclick={() => void copyText(formattedPrompt)}
            disabled={!formattedPrompt}
            class="rounded-lg bg-neutral-800 px-2.5 py-1 text-xs text-neutral-200 hover:bg-neutral-700 disabled:opacity-40 cursor-pointer"
          >{copied ? locale.t("tagger.copied") : locale.t("common.copy")}</button>
          <button
            type="button"
            onclick={() => void handleSavePng()}
            disabled={!formattedPrompt || savingPng}
            class="rounded-lg bg-neutral-800 px-2.5 py-1 text-xs text-neutral-200 hover:bg-neutral-700 disabled:opacity-40 cursor-pointer"
          >{savingPng ? "..." : locale.t("tagger.save_png_tags")}</button>
          <button
            type="button"
            onclick={() => void tagger.runArtistDetection(item.id)}
            disabled={item.detectingArtists}
            class="rounded-lg border border-purple-600/50 bg-purple-600/15 px-2.5 py-1 text-xs text-purple-200 hover:bg-purple-600/25 disabled:opacity-40 cursor-pointer"
          >{item.detectingArtists ? locale.t("tagger.detecting_artists") : locale.t("tagger.find_artists")}</button>
        </div>
      </div>

      <textarea
        readonly
        value={formattedPrompt}
        rows="4"
        aria-label={locale.t("tagger.output_tags")}
        class="w-full rounded-xl border border-neutral-800 bg-neutral-950 p-2.5 font-mono text-xs text-neutral-100 focus:border-indigo-500 focus:outline-none resize-y"
      ></textarea>

      <div class="flex flex-wrap items-center gap-2">
        <button
          type="button"
          onclick={() => onSendToPrompt(formattedPrompt, "positive", false)}
          disabled={!formattedPrompt}
          class="rounded-lg bg-indigo-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-indigo-500 disabled:opacity-40 cursor-pointer"
        >{locale.t("tagger.send_positive")}</button>
        <button
          type="button"
          onclick={() => onSendToPrompt(formattedPrompt, "positive", true)}
          disabled={!formattedPrompt}
          class="rounded-lg bg-neutral-800 px-3 py-1.5 text-xs text-neutral-200 hover:bg-neutral-700 disabled:opacity-40 cursor-pointer"
        >{locale.t("tagger.append_positive")}</button>
        <button
          type="button"
          onclick={() => onSendToPrompt(formattedPrompt, "negative", false)}
          disabled={!formattedPrompt}
          class="rounded-lg bg-neutral-800 px-3 py-1.5 text-xs text-neutral-200 hover:bg-neutral-700 disabled:opacity-40 cursor-pointer"
        >{locale.t("tagger.send_negative")}</button>
      </div>
    </div>

    <!-- Rating pills -->
    {#if item.result.rating_tags.length > 0}
      <div class="flex flex-wrap items-center gap-2 rounded-xl border border-neutral-800 bg-neutral-900/60 px-3 py-2">
        <span class="text-xs font-medium text-neutral-400">{locale.t("tagger.cat.rating")}</span>
        {#each item.result.rating_tags as r (r.name)}
          <span class="inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-[11px] font-medium {ratingClass(r.name)}">
            <span>{r.name.replace(/_/g, " ")}</span>
            <span class="opacity-75 font-mono">{locale.formatPercent(r.confidence * 100, 1)}</span>
          </span>
        {/each}
      </div>
    {/if}

    <!-- Describe with AI -->
    {#if item.result.image_token}
      <InterrogateDescribe
        imageToken={item.result.image_token}
        onapplied={onDescribeApplied}
      />
    {/if}

    <!-- Category tag groups -->
    <div class="space-y-3">
      {#each CATEGORY_GROUPS as group (group.key)}
        {@const list = rawCategoryTags(group.key)}
        {#if list.length > 0}
          <div class="rounded-2xl border border-neutral-800 bg-neutral-900/60 p-3 space-y-2">
            <div class="flex items-center justify-between">
              <span class="text-xs font-semibold text-neutral-300">
                {locale.t(group.labelKey)} ({list.length})
              </span>
            </div>
            <div class="flex flex-wrap gap-1.5">
              {#each list as tag (tag.name)}
                {@const active = isIncluded(tag.name)}
                {@const pct = Math.min(100, Math.max(0, Math.round(tag.confidence * 100)))}
                <div
                  class="group relative inline-flex items-center overflow-hidden rounded-lg border text-xs transition-all {active
                    ? group.badgeClass
                    : 'border-neutral-800 bg-neutral-950/60 text-neutral-500 opacity-60 line-through'}"
                >
                  {#if active}
                    <div
                      class="pointer-events-none absolute inset-y-0 left-0 {group.barClass}"
                      style="width: {pct}%"
                    ></div>
                  {/if}
                  <button
                    type="button"
                    onclick={() => tagger.toggleTag(item.id, tag.name)}
                    class="relative z-10 flex items-center gap-1.5 px-2 py-1 cursor-pointer"
                  >
                    <span>{formatTagName(tag.name, settings)}</span>
                    <span class="font-mono text-[10px] opacity-75">{pct}%</span>
                  </button>
                  <button
                    type="button"
                    onclick={() => tagger.blacklistTag(tag.name)}
                    title={locale.t("tagger.add_blacklist")}
                    aria-label={locale.t("tagger.add_blacklist")}
                    class="relative z-10 px-1.5 py-1 text-neutral-400 opacity-60 hover:opacity-100 hover:text-red-400 cursor-pointer"
                  >×</button>
                </div>
              {/each}
            </div>
          </div>
        {/if}
      {/each}
    </div>
  {:else if item.status === "pending"}
    <div class="rounded-2xl border border-neutral-800 bg-neutral-900/50 p-6 flex flex-wrap items-center justify-between gap-3">
      <span class="text-xs text-neutral-400">{locale.t("tagger.ready_to_tag")}</span>
      <button
        type="button"
        onclick={() => void tagger.runArtistDetection(item.id)}
        disabled={item.detectingArtists || tagger.busy}
        class="rounded-lg border border-purple-600/50 bg-purple-600/15 px-3 py-1.5 text-xs text-purple-200 hover:bg-purple-600/25 disabled:opacity-40 cursor-pointer"
      >{item.detectingArtists ? locale.t("tagger.detecting_artists") : locale.t("tagger.find_artists")}</button>
    </div>
  {/if}

  <!-- Kaloscope 3.0 Artist Matches -->
  {#if item.detectingArtists || (item.artistMatches && item.artistMatches.length > 0)}
    <div class="rounded-2xl border border-purple-900/50 bg-neutral-900/80 p-3.5 space-y-2.5">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <span class="text-xs font-semibold uppercase tracking-wider text-purple-300">
          {locale.t("tagger.artist_matches_title")}
        </span>
        <div class="flex items-center gap-2">
          <button
            type="button"
            onclick={() => {
              tagger.useSafebooru = !tagger.useSafebooru;
              tagger.savePrefs();
              if (item.artistMatches) {
                void tagger.fetchArtistCounts(item.artistMatches.map((a) => a.name));
              }
            }}
            class="rounded-lg border border-neutral-700 bg-neutral-950 px-2 py-0.5 text-[11px] text-neutral-300 hover:border-neutral-500 cursor-pointer"
          >{tagger.useSafebooru ? "Safebooru" : "Danbooru"}</button>
        </div>
      </div>

      {#if item.detectingArtists}
        <p class="text-xs text-neutral-400 py-2">{locale.t("tagger.detecting_artists")}</p>
      {:else if item.artistMatches}
        <div class="space-y-1.5">
          {#each item.artistMatches as artist, idx (artist.name)}
            {@const pct = (artist.confidence * 100).toFixed(1)}
            {@const count = tagger.artistPostCounts[hostKey]?.[artist.name]}
            <!-- svelte-ignore a11y_no_static_element_interactions -->
            <div
              onmouseenter={(e) => void onArtistHover(artist.name, e)}
              onmouseleave={() => { hoveredArtist = null; }}
              class="flex items-center gap-2 rounded-xl border border-neutral-800 bg-neutral-950/60 px-2.5 py-1.5 text-xs"
            >
              <span class="w-4 text-[10px] font-mono text-neutral-500">#{idx + 1}</span>
              <button
                type="button"
                onclick={() => void copyText(formatTagName(artist.name, settings))}
                class="flex-1 min-w-0 text-left text-neutral-200 hover:text-white truncate cursor-pointer"
                title={locale.t("common.copy")}
              >{formatTagName(artist.name, settings)}</button>
              {#if count !== undefined}
                <span class="text-[10px] text-neutral-500 font-mono">{count.toLocaleString()}</span>
              {/if}
              <div class="w-16 h-1.5 rounded-full bg-neutral-800 overflow-hidden shrink-0">
                <div class="h-full bg-purple-500" style="width: {Math.min(100, artist.confidence * 100)}%"></div>
              </div>
              <span class="w-11 text-right font-mono text-[11px] text-purple-300 shrink-0">{pct}%</span>
              <button
                type="button"
                onclick={() => addArtistToWhitelist(artist.name)}
                title={locale.t("tagger.add_whitelist")}
                class="rounded px-1.5 py-0.5 text-[11px] text-neutral-400 hover:bg-neutral-800 hover:text-white cursor-pointer"
              >+</button>
              <button
                type="button"
                onclick={() => void openExternalUrl(booruArtistUrl(artist.name))}
                title={tagger.useSafebooru ? "Safebooru" : "Danbooru"}
                aria-label={tagger.useSafebooru ? "Safebooru" : "Danbooru"}
                class="rounded p-1 text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200 cursor-pointer"
              >
                <svg xmlns="http://www.w3.org/2000/svg" class="h-3.5 w-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/><polyline points="15 3 21 3 21 9"/><line x1="10" y1="14" x2="21" y2="3"/></svg>
              </button>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  {/if}
</div>

{#if hoveredArtist}
  <div
    use:portal
    class="pointer-events-none fixed z-[160] w-48 overflow-hidden rounded-xl border border-neutral-700 bg-neutral-900 p-1.5 shadow-2xl"
    style="left: {hoveredArtist.x}px; top: {hoveredArtist.y}px;"
  >
    {#if hoveredArtist.loading}
      <div class="flex h-36 items-center justify-center text-xs text-neutral-400">
        {locale.t("tagger.loading_preview")}
      </div>
    {:else if hoveredArtist.url}
      <img src={hoveredArtist.url} alt={hoveredArtist.name} class="max-h-48 w-full rounded-lg object-cover" />
    {:else}
      <div class="flex h-20 items-center justify-center text-xs text-neutral-500">
        {locale.t("tagger.no_preview")}
      </div>
    {/if}
  </div>
{/if}
