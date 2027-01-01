<script lang="ts">
  import { portal } from "../../utils/portal.js";
  import { computePromptDiff, type PromptDiffResult } from "../../utils/promptDiff.js";
  import { generation } from "../../stores/generation.svelte.js";
  import { gallery, isVideoImage } from "../../stores/gallery.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { connection } from "../../stores/connection.svelte.js";
  import { scrollCapture } from "../../utils/scrollCapture.js";
  import { models } from "../../stores/models.svelte.js";
  import { lazyThumbnail } from "../../utils/lazyThumbnail.js";
  import { formatGenerationTime } from "../../utils/localeFormat.js";
  import { compare } from "../../stores/compare.svelte.js";
  import { artistFavourites } from "../../artist-gallery/favourites.svelte.js";
  import { artistLocalPreviews } from "../../stores/artistLocalPreviews.svelte.js";
  import type { ArtistPreviewVariant } from "../../artist-gallery/previewRecipe.js";
  import { createArtistGalleryStore } from "../../artist-gallery/store.svelte.js";
  import { cachedSrc } from "../../artist-gallery/imageCache.js";
  import { artistInsert } from "../../stores/artistInsert.svelte.js";
  import type { ArtistSearchHit } from "../../artist-gallery/types.js";
  import {
    FAVOURITE_GROUPS,
    FAVOURITE_SORTS,
    UNCATEGORISED_GROUP,
    groupFavouriteHits,
    sortFavouriteHits,
    type FavouriteGroup,
    type FavouriteSort,
  } from "../../artist-gallery/favouriteOrder.js";
  import FavouritesManager from "../../artist-gallery/components/FavouritesManager.svelte";
  import ContextMenu, { type ContextMenuItem } from "../ui/ContextMenu.svelte";
  import LoraGallery from "./LoraGallery.svelte";
  import CheckpointGallery from "./CheckpointGallery.svelte";
  import CompareGrid from "./CompareGrid.svelte";
  import StyleManager from "./StyleManager.svelte";
  import StyleCreatorPanel from "./StyleCreatorPanel.svelte";
  import CharactersPanel from "./CharactersPanel.svelte";
  import WildcardsPanel from "./WildcardsPanel.svelte";
  import { savedCharacters } from "../../stores/savedCharacters.svelte.js";
  import ScheduleBuilder from "./ScheduleBuilder.svelte";
  import VideoTimelinePanel from "../video/VideoTimelinePanel.svelte";
  import { videoTimeline } from "../../stores/videoTimeline.svelte.js";
  import { styles as stylesStore } from "../../stores/styles.svelte.js";
  import { promptPresets } from "../../stores/promptPresets.svelte.js";
  import { notes } from "../../stores/notes.svelte.js";
  import type { OutputImage } from "../../types/index.js";
  import { detectArtistsInPrompt } from "../../artist-gallery/detection.js";
  import { cdnVariantCountOf, imageExtOf, imageIdForVariant } from "../../artist-gallery/variants.js";
  import {
    sendImageToVideoFrame,
    addImageToVideoReference,
    videoReferenceSlotsFree,
  } from "../../utils/galleryActions.js";
  import { H3_MAX_REF_IMAGES } from "../../utils/videoParams.js";

  interface Props {
    onupscale: (image: OutputImage) => void;
    oninpaint: (image: OutputImage) => void;
    onrefine: (image: OutputImage) => void;
    oncontextmenu?: (image: OutputImage, x: number, y: number) => void;
    /** Desktop drawer: only the tab row shows while collapsed. */
    collapsed?: boolean;
    /** Desktop drawer: shows the collapse button at the right end of the tab row. */
    ontogglecollapse?: () => void;
  }

  let { onupscale, oninpaint, onrefine, oncontextmenu, collapsed = false, ontogglecollapse }: Props = $props();

  type TabId = "loras" | "checkpoints" | "images" | "prompts" | "wildcards" | "characters" | "compare" | "artists" | "styles" | "style_creator" | "schedule" | "timeline" | "notes";

  const TAB_KEY = "mooshieui.bottomPanel.activeTab.v1";

  const showCheckpointsTab = $derived(models.checkpoints.length > 10 || generation.devMode);
  const isVideoMode = $derived(generation.mode === "video");

  let activeTab = $state<TabId>(
    (typeof window !== "undefined" && (localStorage.getItem(TAB_KEY) as TabId | null)) || "loras"
  );

  $effect(() => {
    try { localStorage.setItem(TAB_KEY, activeTab); } catch {}
  });

  const allTabs: TabId[] = ["loras", "checkpoints", "images", "prompts", "wildcards", "characters", "artists", "styles", "style_creator", "schedule", "compare", "notes"];
  // Video mode keeps only the tabs that mean something for H3: its own LoRAs
  // (the tab then lists MiniMax H3 LoRAs only), session output, prompt history
  // and notes. Checkpoints do not apply to the H3 stack, and artists / artist
  // styles / scheduling / compare are all booru-tag or image-grid features with
  // no video equivalent.
  const videoTabs: TabId[] = ["loras", "images", "prompts", "timeline", "notes"];
  // NovelAI generates server-side: no LoRA support, and the compare grid and
  // scheduled-batch runner are local-ComfyUI features, so all three tabs are
  // hidden entirely while a NAI model is selected.
  const visibleTabs = $derived.by(() => {
    if (isVideoMode) {
      return generation.videoUseComfyCloud
        ? videoTabs.filter((t) => t !== "loras" && t !== "timeline")
        : videoTabs;
    }
    let tabs = allTabs;
    if (!showCheckpointsTab) tabs = tabs.filter((t) => t !== "checkpoints");
    if (generation.isNovelAi || generation.isComfyPartner) {
      tabs = tabs.filter((t) => t !== "loras" && t !== "compare" && t !== "schedule");
    }
    return tabs;
  });

  // Snap to a valid tab whenever the visible set shrinks out from under the
  // selection (mode switch, or the checkpoints count dropping below the
  // threshold).
  $effect(() => {
    if (!visibleTabs.includes(activeTab)) {
      activeTab = visibleTabs[0];
    }
  });
  const tabLabelKeys: Record<TabId, string> = {
    loras: "bottom_panel.tab.loras",
    checkpoints: "bottom_panel.tab.checkpoints",
    images: "bottom_panel.tab.images",
    prompts: "bottom_panel.tab.prompts",
    wildcards: "bottom_panel.tab.wildcards",
    characters: "bottom_panel.tab.characters",
    compare: "bottom_panel.tab.compare",
    artists: "bottom_panel.tab.artists",
    styles: "bottom_panel.tab.styles",
    style_creator: "bottom_panel.tab.style_creator",
    schedule: "bottom_panel.tab.schedule",
    timeline: "bottom_panel.tab.timeline",
    notes: "bottom_panel.tab.notes",
  };

  /** The session-output tab is labelled "Videos" in video mode. */
  function tabLabelKey(tab: TabId): string {
    if (tab === "images" && isVideoMode) return "bottom_panel.tab.videos";
    return tabLabelKeys[tab];
  }

  // Prompt history
  const sortedPromptHistory = $derived(
    [...generation.promptHistory]
      .sort((a, b) => {
        if (a.favorite !== b.favorite) return a.favorite ? -1 : 1;
        return b.createdAt - a.createdAt;
      })
  );

  function historyLabel(ts: number): string {
    return new Date(ts).toLocaleString(locale.intlTag, {
      month: "short",
      day: "numeric",
      hour: "2-digit",
      minute: "2-digit",
    });
  }

  // Badge counts
  const activeLoraCount = $derived(
    (isVideoMode ? generation.videoLoras : generation.loras).filter((l) => l.enabled && l.name).length
  );
  // Video mode shows only this session's videos, so the "Videos" tab never
  // lists images left over from an earlier image-mode run.
  const sessionOutputs = $derived(
    isVideoMode ? gallery.sessionImages.filter(isVideoImage) : gallery.sessionImages
  );
  const sessionImageCount = $derived(sessionOutputs.length);
  const favoriteCount = $derived(
    generation.promptHistory.filter((p) => p.favorite).length
  );

  let imageSearch = $state("");
  let promptSearch = $state("");
  let promptDiffEnabled = $state(false);

  const promptDiffByEntryId = $derived.by(() => {
    const map = new Map<string, { pos: PromptDiffResult; neg: PromptDiffResult | null; hasPrev: boolean }>();
    if (!promptDiffEnabled) return map;
    const chrono = [...generation.promptHistory].sort((a, b) => a.createdAt - b.createdAt);
    for (let i = 0; i < chrono.length; i++) {
      const entry = chrono[i];
      let prev: (typeof chrono)[number] | undefined;
      for (let j = i - 1; j >= 0; j--) {
        if (chrono[j].mode === entry.mode) {
          prev = chrono[j];
          break;
        }
      }
      if (!prev && i > 0) prev = chrono[i - 1];
      if (!prev) {
        map.set(entry.id, {
          pos: computePromptDiff(entry.positivePrompt || "", entry.positivePrompt || ""),
          neg: entry.negativePrompt
            ? computePromptDiff(entry.negativePrompt, entry.negativePrompt)
            : null,
          hasPrev: false,
        });
      } else {
        const pos = computePromptDiff(prev.positivePrompt || "", entry.positivePrompt || "");
        const neg =
          entry.negativePrompt || prev.negativePrompt
            ? computePromptDiff(prev.negativePrompt || "", entry.negativePrompt || "")
            : null;
        map.set(entry.id, { pos, neg, hasPrev: true });
      }
    }
    return map;
  });

  const filteredSessionImages = $derived.by(() => {
    const q = imageSearch.toLowerCase().trim();
    if (!q) return sessionOutputs;
    return sessionOutputs.filter((img) =>
      img.filename.toLowerCase().includes(q)
    );
  });

  const filteredPromptHistory = $derived.by(() => {
    const q = promptSearch.toLowerCase().trim();
    if (!q) return sortedPromptHistory;
    return sortedPromptHistory.filter(
      (entry) =>
        (entry.positivePrompt || "").toLowerCase().includes(q) ||
        (entry.negativePrompt || "").toLowerCase().includes(q)
    );
  });

  // Card size sliders (persisted)
  const CARD_SIZE_KEY = "mooshieui.bottomPanel.cardSize.v1";

  function loadCardSizes(): { lora: number; image: number } {
    try {
      const raw = localStorage.getItem(CARD_SIZE_KEY);
      if (raw) return JSON.parse(raw);
    } catch {}
    return { lora: 120, image: 72 };
  }

  const savedSizes = loadCardSizes();
  let loraCardSize = $state(savedSizes.lora);
  let imageCardSize = $state(savedSizes.image);

  $effect(() => {
    try {
      localStorage.setItem(CARD_SIZE_KEY, JSON.stringify({ lora: loraCardSize, image: imageCardSize }));
    } catch {}
  });

  $effect(() => {
    const handler = () => {
      activeTab = "characters";
      if (collapsed) ontogglecollapse?.();
    };
    window.addEventListener("mooshie:open-characters-panel", handler);
    return () => window.removeEventListener("mooshie:open-characters-panel", handler);
  });

  // ---------------------------------------------------------------------------
  // Favourite artists tab
  // ---------------------------------------------------------------------------
  const artistStore = $derived(
    connection.artistGalleryManifestUrl
      ? createArtistGalleryStore(connection.artistGalleryManifestUrl)
      : null
  );

  // Ensure the manifest + search index are loaded the first time the tab is
  // viewed so cards can render thumbnails without visiting the gallery page.
  $effect(() => {
    // The Style Creator draws from the same index the Artists tab uses.
    const wantsIndex = (activeTab === "artists" && !!artistStore) || activeTab === "style_creator";
    if (!wantsIndex) return;
    if (connection.artistGalleryManifestUrl) {
      void gallery.loadArtistIndex(connection.artistGalleryManifestUrl);
    }
    // Everything below is the Artists tab's own manifest load.
    if (activeTab !== "artists" || !artistStore) return;
    if (!artistStore.manifest && !artistStore.manifestLoading) {
      void artistStore.init();
    }
    if (artistStore.allEntries.length === 0 && !artistStore.allEntriesLoading) {
      artistStore.allEntriesLoading = true;
      artistStore.client
        .loadSearchIndex()
        .then((entries) => {
          artistStore.allEntries = entries;
        })
        .catch((err) => {
          artistStore.allEntriesError = err instanceof Error ? err.message : String(err);
        })
        .finally(() => {
          artistStore.allEntriesLoading = false;
        });
    }
  });

  let artistSearch = $state("");
  let artistCategoryFilter = $state<"all" | "__uncat" | string>("all");
  let artistCardSize = $state(110);

  const ARTIST_CARD_SIZE_KEY = "mooshieui.bottomPanel.artistCardSize.v1";
  try {
    const raw = localStorage.getItem(ARTIST_CARD_SIZE_KEY);
    if (raw) {
      const n = parseInt(raw, 10);
      if (!isNaN(n)) artistCardSize = Math.max(72, Math.min(200, n));
    }
  } catch {}
  $effect(() => {
    try { localStorage.setItem(ARTIST_CARD_SIZE_KEY, String(artistCardSize)); } catch {}
  });

  // Sort, grouping and collapsed groups for the favourites list.
  const ARTIST_ORDER_KEY = "mooshieui.bottomPanel.artistOrder.v1";
  let artistSort = $state<FavouriteSort>("added_desc");
  let artistGroup = $state<FavouriteGroup>("none");
  /** Collapsed group keys, prefixed by grouping mode ("category:cat_x", "letter:A"). */
  let artistCollapsed = $state<string[]>([]);
  try {
    const raw = localStorage.getItem(ARTIST_ORDER_KEY);
    if (raw) {
      const parsed = JSON.parse(raw);
      if (FAVOURITE_SORTS.includes(parsed?.sort)) artistSort = parsed.sort;
      if (FAVOURITE_GROUPS.includes(parsed?.group)) artistGroup = parsed.group;
      if (Array.isArray(parsed?.collapsed)) {
        artistCollapsed = parsed.collapsed.filter((k: unknown): k is string => typeof k === "string");
      }
    }
  } catch {}
  $effect(() => {
    const payload = { sort: artistSort, group: artistGroup, collapsed: artistCollapsed };
    try { localStorage.setItem(ARTIST_ORDER_KEY, JSON.stringify(payload)); } catch {}
  });

  function artistGroupCollapseKey(key: string): string {
    return `${artistGroup}:${key}`;
  }

  function toggleArtistGroup(key: string) {
    const k = artistGroupCollapseKey(key);
    artistCollapsed = artistCollapsed.includes(k)
      ? artistCollapsed.filter((c) => c !== k)
      : [...artistCollapsed, k];
  }

  // Right-click a favourite card to move it to a category or unfavourite it.
  let artistMenu = $state<{ slug: string; x: number; y: number } | null>(null);
  let showArtistFavouritesManager = $state(false);

  const artistMenuItems = $derived.by((): ContextMenuItem[] => {
    const menu = artistMenu;
    if (!menu) return [];
    const current = artistFavourites.favourites[menu.slug]?.categoryId ?? null;
    const label = (name: string, active: boolean) => (active ? `✓ ${name}` : name);
    return [
      {
        label: label(locale.t("artist_gallery.cat_uncategorised"), current === null),
        action: () => artistFavourites.setCategory(menu.slug, null),
      },
      ...artistFavourites.categories.map((cat) => ({
        label: label(cat.name, current === cat.id),
        action: () => artistFavourites.setCategory(menu.slug, cat.id),
      })),
      {
        label: locale.t("artist_gallery.cat_new"),
        action: () => (showArtistFavouritesManager = true),
        separator: true,
      },
      {
        label: locale.t("bottom_panel.unfavorite"),
        action: () => artistFavourites.remove(menu.slug),
        destructive: true,
      },
    ];
  });

  /** Resolve a favourite slug → ArtistSearchHit from the loaded index. */
  const favouriteArtistHits = $derived.by((): ArtistSearchHit[] => {
    const favMap = artistFavourites.favourites;
    const entries = artistStore?.allEntries ?? [];
    const bySlug = new Map<string, ArtistSearchHit>();
    for (const e of entries) bySlug.set(e.slug, e);
    const hits: ArtistSearchHit[] = [];
    // Unordered here; filteredFavouriteArtists applies the chosen sort.
    for (const fav of Object.values(favMap)) {
      const hit = bySlug.get(fav.slug);
      if (hit) {
        hits.push(hit);
      } else {
        // Index not yet loaded (or tag gone from index). Provide a stub so
        // the card still renders with a working tag + heart.
        hits.push({
          slug: fav.slug,
          tag: `@${fav.slug}`,
          imageId: "",
          postCount: 0,
          shard: "",
          hasImage: false,
        });
      }
    }
    return hits;
  });

  const filteredFavouriteArtists = $derived.by(() => {
    const q = artistSearch.toLowerCase().trim();
    let list = favouriteArtistHits;
    if (artistCategoryFilter !== "all") {
      list = list.filter((hit) => {
        const fav = artistFavourites.favourites[hit.slug];
        if (!fav) return false;
        if (artistCategoryFilter === "__uncat") return fav.categoryId === null;
        return fav.categoryId === artistCategoryFilter;
      });
    }
    if (q) {
      list = list.filter(
        (hit) =>
          hit.slug.toLowerCase().includes(q) || hit.tag.toLowerCase().includes(q)
      );
    }
    return sortFavouriteHits(list, artistFavourites.favourites, artistSort);
  });

  const groupedFavouriteArtists = $derived(
    groupFavouriteHits(
      filteredFavouriteArtists,
      artistGroup,
      artistFavourites.favourites,
      artistFavourites.categories,
      artistSort,
    ),
  );

  function artistVariantCount(hit: ArtistSearchHit): number {
    if (hit.hasImage) return cdnVariantCountOf(hit);
    return Math.max(1, artistLocalPreviews.variantCount(hit.slug));
  }

  /**
   * Variant a favourite card shows (1-based). The choice lives in the shared
   * artist store, so a card flipped here is flipped on the Artists page too.
   */
  function artistVariantOf(hit: ArtistSearchHit): number {
    return Math.min(artistStore?.resolveVariant(hit.slug) ?? 1, artistVariantCount(hit));
  }

  /** Most variants any favourite ships; drives the toolbar toggle (1 = hide it). */
  const favouriteVariantCount = $derived(
    favouriteArtistHits.reduce((m, hit) => Math.max(m, artistVariantCount(hit)), 1),
  );

  function flipArtistVariant(hit: ArtistSearchHit, e: MouseEvent) {
    e.stopPropagation();
    const count = artistVariantCount(hit);
    if (!artistStore || count < 2) return;
    artistStore.setVariant(hit.slug, (artistVariantOf(hit) % count) + 1);
  }

  function artistThumbUrl(hit: ArtistSearchHit): string {
    if (!hit.hasImage || !hit.imageId) {
      const variant: ArtistPreviewVariant = artistVariantOf(hit) >= 2 ? 2 : 1;
      return artistLocalPreviews.srcOf(hit.slug, variant);
    }
    const m = artistStore?.manifest;
    if (!m) return "";
    const imageId = imageIdForVariant(hit, artistVariantOf(hit));
    return `${m.imageBaseUrl}/${m.releasePrefix}/images/${imageId}.${imageExtOf(m)}`;
  }

  function applyArtistTag(hit: ArtistSearchHit) {
    // Delegate to the shared store so the same replace/append confirmation
    // modal that the gallery page uses is reused here.
    artistInsert.request(hit.tag);
  }

  function displayArtistTag(tag: string): string {
    return tag.replace(/^@/, "").replace(/\\([()[\]]])/g, "$1").replace(/_/g, " ");
  }

  const detectedArtists = $derived.by(() => {
    if (gallery.artistIndexReady && gallery.artistTagIndex.size > 0) {
      return detectArtistsInPrompt(generation.positivePrompt, gallery.artistTagIndex);
    }
    return [];
  });

  function isArtistInPrompt(tag: string): boolean {
    if (gallery.artistIndexReady && gallery.artistTagIndex.size > 0) {
      const normalizedTag = tag.replace(/^@+/, "").toLowerCase().replace(/\s+/g, "_");
      const targetHit = gallery.artistTagIndex.get(normalizedTag);
      if (targetHit) {
        return detectedArtists.some((d) => d.slug === targetHit.slug);
      }
    }
    // Simple fallback
    const cleanTag = tag.replace(/^@+/, "").toLowerCase().trim();
    if (!cleanTag) return false;
    const promptLower = (generation.positivePrompt || "").toLowerCase();
    return promptLower.includes(cleanTag);
  }

  // ---------------------------------------------------------------------------
  // Floating action bar (portal approach — escapes overflow-hidden)
  // ---------------------------------------------------------------------------
  let hoveredImage = $state<OutputImage | null>(null);
  let actionBarPos = $state<{ x: number; y: number } | null>(null);
  let hideTimer: ReturnType<typeof setTimeout> | null = null;

  function showActionBar(image: OutputImage, el: HTMLElement) {
    if (hideTimer) { clearTimeout(hideTimer); hideTimer = null; }
    const rect = el.getBoundingClientRect();
    hoveredImage = image;
    actionBarPos = { x: rect.left + rect.width / 2, y: rect.bottom };
  }

  function scheduleHideActionBar() {
    if (hideTimer) clearTimeout(hideTimer);
    hideTimer = setTimeout(() => { hoveredImage = null; actionBarPos = null; }, 80);
  }

  function cancelHideActionBar() {
    if (hideTimer) { clearTimeout(hideTimer); hideTimer = null; }
  }

  /**
   * Delete the image under the floating bar, then re-target the bar to whatever
   * image shifts into the same grid slot. The slot's screen position is fixed,
   * so the bar stays put and the user can keep clicking delete to remove the
   * latest image at that position one after another.
   */
  async function deleteHoveredImage(image: OutputImage) {
    const idx = filteredSessionImages.indexOf(image);
    await gallery.deleteImage(image);
    const remaining = filteredSessionImages;
    if (idx < 0 || idx >= remaining.length) {
      // The deleted image was the last in its slot — nothing took its place.
      hoveredImage = null;
      actionBarPos = null;
      return;
    }
    hoveredImage = remaining[idx];
  }

  async function makeVideoFromImage(image: OutputImage) {
    try {
      await sendImageToVideoFrame(image);
      gallery.showToast(locale.t("gallery.toast.loaded_video_frame"), "success");
    } catch (e) {
      console.error("Failed to load image as a video frame:", e);
      gallery.showToast(locale.t("gallery.toast.failed_load"), "error");
    }
  }

  async function addImageAsVideoReference(image: OutputImage) {
    if (videoReferenceSlotsFree() === 0) {
      gallery.showToast(
        locale.t("gallery.toast.video_refs_full", { count: H3_MAX_REF_IMAGES }),
        "error",
      );
      return;
    }
    try {
      const slot = await addImageToVideoReference(image);
      gallery.showToast(
        locale.t("gallery.toast.loaded_video_reference", { index: slot }),
        "success",
      );
    } catch (e) {
      console.error("Failed to add image as a video reference:", e);
      gallery.showToast(locale.t("gallery.toast.failed_load"), "error");
    }
  }

  function confirmDeleteAllSessionImages() {
    const count = sessionOutputs.length;
    if (count === 0) return;
    const confirmKey = isVideoMode
      ? 'bottom_panel.delete_all_videos_confirm'
      : 'bottom_panel.delete_all_confirm';
    if (!confirm(locale.t(confirmKey, { count: String(count) }))) return;
    hoveredImage = null;
    actionBarPos = null;
    // In video mode the sweep is scoped to videos so any images generated
    // earlier in the same session survive.
    void gallery.deleteAllSessionImages(isVideoMode ? isVideoImage : undefined);
  }

  function actionBarOut(node: Element, { duration = 260 } = {}) {
    return {
      duration,
      css: (t: number) => {
        let ty = 0, sy = 1, op = 1;
        if (t > 0.8) {
          const p = (1 - t) / 0.2;
          ty = 0 + p * 1;
          sy = 1 + p * 0.02;
        } else if (t > 0.65) {
          const p = (0.8 - t) / 0.15;
          ty = 1 + p * -2;
          sy = 1.02 + p * -0.06;
        } else if (t > 0.4) {
          const p = (0.65 - t) / 0.25;
          ty = -1 + p * 4;
          sy = 0.96 + p * 0.12;
        } else {
          const p = (0.4 - t) / 0.4;
          ty = 3 + p * -9;
          sy = 1.08 + p * -0.78;
          op = 1 - p;
        }
        return `
          transform: translateX(-50%) translateY(${ty}px) scaleY(${sy});
          opacity: ${op};
        `;
      }
    };
  }
</script>

<div class="flex flex-col h-full min-w-0">
  <!-- Tab bar (tabs scroll horizontally when many/long; the collapse button stays at the right) -->
  <div class="flex items-center shrink-0 {collapsed ? '' : 'border-b border-neutral-800'}">
  <div class="flex flex-1 min-w-0 items-center gap-0.5 px-2 pt-1 pb-0.5 overflow-x-auto overflow-y-hidden">
    {#each visibleTabs as tab}
      <button
        onclick={() => { activeTab = tab; if (collapsed) ontogglecollapse?.(); }}
        class="group shrink-0 whitespace-nowrap px-3 py-1.5 text-[11px] font-medium rounded-t-md transition-colors flex items-center gap-1.5 {activeTab === tab && !collapsed
          ? 'bg-neutral-800/80 text-neutral-100 border-b-2 border-indigo-500'
          : 'text-neutral-500 hover:text-neutral-300 hover:bg-neutral-800/40'}"
      >
        {#if tab === "loras"}
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2L2 7l10 5 10-5-10-5z"/><path d="M2 17l10 5 10-5"/><path d="M2 12l10 5 10-5"/></svg>
        {:else if tab === "checkpoints"}
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 16V8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16z"/><polyline points="3.27 6.96 12 12.01 20.73 6.96"/><line x1="12" y1="22.08" x2="12" y2="12"/></svg>
        {:else if tab === "images" && isVideoMode}
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="2" width="20" height="20" rx="2.18" ry="2.18"/><line x1="7" y1="2" x2="7" y2="22"/><line x1="17" y1="2" x2="17" y2="22"/><line x1="2" y1="12" x2="22" y2="12"/><line x1="2" y1="7" x2="7" y2="7"/><line x1="2" y1="17" x2="7" y2="17"/><line x1="17" y1="17" x2="22" y2="17"/><line x1="17" y1="7" x2="22" y2="7"/></svg>
        {:else if tab === "images"}
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="18" height="18" rx="2" ry="2"/><circle cx="8.5" cy="8.5" r="1.5"/><polyline points="21 15 16 10 5 21"/></svg>
        {:else if tab === "prompts"}
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/></svg>
        {:else if tab === "wildcards"}
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="18" height="18" rx="2"/><circle cx="8.5" cy="8.5" r="1"/><circle cx="15.5" cy="15.5" r="1"/><circle cx="15.5" cy="8.5" r="1"/><circle cx="8.5" cy="15.5" r="1"/></svg>
        {:else if tab === "characters"}
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M17 21v-2a4 4 0 0 0-4-4H5a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/><path d="M23 21v-2a4 4 0 0 0-3-3.87"/><path d="M16 3.13a4 4 0 0 1 0 7.75"/></svg>
        {:else if tab === "compare"}
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="7" height="7"/><rect x="14" y="3" width="7" height="7"/><rect x="3" y="14" width="7" height="7"/><rect x="14" y="14" width="7" height="7"/></svg>
        {:else if tab === "artists"}
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M20.84 4.61a5.5 5.5 0 0 0-7.78 0L12 5.67l-1.06-1.06a5.5 5.5 0 0 0-7.78 7.78l1.06 1.06L12 21.23l7.78-7.78 1.06-1.06a5.5 5.5 0 0 0 0-7.78z"/></svg>
        {:else if tab === "styles"}
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="12 2 15 9 22 9.5 16.5 14.5 18.5 22 12 18 5.5 22 7.5 14.5 2 9.5 9 9 12 2"/></svg>
        {:else if tab === "style_creator"}
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M15 4V2"/><path d="M15 16v-2"/><path d="M8 9h2"/><path d="M20 9h2"/><path d="M17.8 11.8 19 13"/><path d="M15 9h0"/><path d="M17.8 6.2 19 5"/><path d="m3 21 9-9"/><path d="M12.2 6.2 11 5"/></svg>
        {:else if tab === "schedule"}
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><polyline points="12 6 12 12 16 14"/></svg>
        {:else if tab === "timeline"}
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="4" width="14" height="5" rx="1"/><rect x="6" y="15" width="14" height="5" rx="1"/><line x1="2" y1="12" x2="22" y2="12"/></svg>
        {:else if tab === "notes"}
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><polyline points="14 2 14 8 20 8"/><line x1="16" y1="13" x2="8" y2="13"/><line x1="16" y1="17" x2="8" y2="17"/><polyline points="10 9 9 9 8 9"/></svg>
        {/if}
        {locale.t(tabLabelKey(tab))}
        {#if tab === "loras" && activeLoraCount > 0}
          <span class="text-[10px] font-mono tabular-nums text-neutral-500">{activeLoraCount}</span>
        {:else if tab === "images" && sessionImageCount > 0}
          <span class="text-[10px] font-mono tabular-nums text-neutral-500">{sessionImageCount}</span>
        {:else if tab === "prompts" && favoriteCount > 0}
          <span class="text-[10px] font-mono tabular-nums text-neutral-500">{favoriteCount}</span>
        {:else if tab === "characters" && savedCharacters.currentCharacters.length > 0}
          <span class="text-[10px] font-mono tabular-nums text-neutral-500">{savedCharacters.currentCharacters.length}</span>
        {:else if tab === "artists" && artistFavourites.count > 0}
          <span class="text-[10px] font-mono tabular-nums text-neutral-500">{artistFavourites.count}</span>
        {:else if tab === "compare" && compare.enabled}
          <span class="text-[10px] font-mono tabular-nums text-neutral-500">{compare.cellCount}</span>
        {:else if tab === "timeline" && videoTimeline.enabled && videoTimeline.segments.length > 0}
          <span class="text-[10px] font-mono tabular-nums text-neutral-500">{videoTimeline.segments.length}</span>
        {:else if tab === "styles" && (stylesStore.activeStyles.length > 0 || promptPresets.activeEntries.length > 0)}
          <span class="text-[10px] font-mono tabular-nums text-neutral-500">{stylesStore.activeStyles.length + promptPresets.activeEntries.length}</span>
        {/if}
      </button>
    {/each}
  </div>
  {#if ontogglecollapse}
    <button
      type="button"
      onclick={ontogglecollapse}
      class="mr-2 ml-1 flex size-7 shrink-0 items-center justify-center rounded-md text-neutral-400 transition-colors hover:bg-neutral-800 hover:text-neutral-100"
      title={collapsed ? locale.t('generation.panel.expand_bottom') : locale.t('generation.panel.collapse_bottom')}
      aria-label={collapsed ? locale.t('generation.panel.expand_bottom') : locale.t('generation.panel.collapse_bottom')}
      aria-expanded={!collapsed}
    >
      <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4 transition-transform {collapsed ? 'rotate-180' : ''}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="6 9 12 15 18 9"/></svg>
    </button>
  {/if}
  </div>

  <!-- Tab content -->
  {#if !collapsed}
  <div class="flex-1 min-h-0 min-w-0 overflow-auto [scrollbar-gutter:stable]">
    {#if activeTab === "loras"}
      <LoraGallery cardSize={loraCardSize} onCardSizeChange={(s) => { loraCardSize = s; }} />    {:else if activeTab === "checkpoints"}
      <CheckpointGallery />    {:else if activeTab === "images"}
      <!-- Storage expiry warning (browser mode) -->
      {#if gallery.hasExpiry}
        <div class="mx-2 mt-1.5 mb-1 px-3 py-2 rounded-lg bg-amber-900/30 border border-amber-700/50 text-amber-300 text-[11px] flex items-center gap-2 shrink-0">
          <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4 shrink-0" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M10.29 3.86L1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z"/><line x1="12" y1="9" x2="12" y2="13"/><line x1="12" y1="17" x2="12.01" y2="17"/></svg>
          <span>
            {locale.t('gallery.expiry_warning')}
            {#if gallery.expiringWithin24h > 0}
              <strong class="text-amber-200">{locale.t('gallery.expiry_soon', { count: String(gallery.expiringWithin24h) })}</strong>
            {/if}
            {#if gallery.storageInfo}
              <span class="text-amber-400/70 ml-1">({gallery.storageLabel})</span>
            {/if}
          </span>
        </div>
      {/if}
      <!-- Session History -->
      {#if sessionOutputs.length === 0}
        <div class="flex items-center justify-center h-full text-neutral-500 text-xs">
          <p>{locale.t(isVideoMode ? 'bottom_panel.no_videos' : 'bottom_panel.no_images')}</p>
        </div>
      {:else}
        <div class="flex flex-col h-full">
          <div class="px-2 pt-1.5 pb-1 shrink-0 flex items-center gap-2">
            <input
              type="text"
              bind:value={imageSearch}
              placeholder={locale.t(isVideoMode ? 'bottom_panel.video_search_placeholder' : 'bottom_panel.image_search_placeholder')}
              class="flex-1 bg-neutral-800 border border-neutral-700 rounded px-2.5 py-1 text-xs text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
            />
            <div use:scrollCapture>
              <input
                type="range"
                min="48"
                max="160"
                bind:value={imageCardSize}
                class="w-16 h-4 accent-indigo-500 cursor-pointer"
                title={locale.t('bottom_panel.card_size')}
              />
            </div>
            <button
              type="button"
              class="shrink-0 w-7 h-7 flex items-center justify-center rounded border border-neutral-700 text-neutral-400 hover:border-red-500 hover:text-red-300 hover:bg-red-600/10 transition-colors"
              title={locale.t('bottom_panel.delete_all')}
              aria-label={locale.t('bottom_panel.delete_all')}
              onclick={confirmDeleteAllSessionImages}
            >
              <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="3 6 5 6 21 6"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/><line x1="10" y1="11" x2="10" y2="17"/><line x1="14" y1="11" x2="14" y2="17"/></svg>
            </button>
          </div>
          {#if filteredSessionImages.length === 0}
            <div class="flex items-center justify-center flex-1 text-neutral-500 text-xs">
              <p>{locale.t(isVideoMode ? 'bottom_panel.no_video_results' : 'bottom_panel.no_image_results')}</p>
            </div>
          {:else}
            <div class="flex-1 min-h-0 overflow-y-auto [scrollbar-gutter:stable] px-2 py-2">
              <div class="grid gap-2" style="grid-template-columns: repeat(auto-fill, minmax(min({imageCardSize}px, 100%), 1fr)); align-content: start;">
              {#each filteredSessionImages as image}
                <div
                  class="relative w-full rounded-lg overflow-hidden border transition-colors {hoveredImage === image ? 'border-indigo-500' : 'border-neutral-800'}"
                  style="aspect-ratio: 1 / 1;"
                  oncontextmenu={(e) => { if (oncontextmenu) { e.preventDefault(); oncontextmenu(image, e.clientX, e.clientY); } }}
                  onmouseenter={(e) => showActionBar(image, e.currentTarget as HTMLElement)}
                  onmouseleave={() => scheduleHideActionBar()}
                >
                  <button
                    class="absolute inset-0 w-full h-full"
                    title={isVideoImage(image) ? locale.t("gallery.play_video") : image.filename}
                    onclick={() => gallery.openLightbox(image)}
                  >
                    <img
                      use:lazyThumbnail={{ image }}
                      alt={image.filename}
                      class="w-full h-full object-cover {gallery.shouldBlur(image) ? 'blur-lg scale-110' : ''}"
                    />
                  </button>
                  {#if isVideoImage(image)}
                    <div class="absolute inset-0 flex items-center justify-center pointer-events-none">
                      <div class="w-8 h-8 rounded-full bg-black/60 flex items-center justify-center">
                        <svg class="w-4 h-4 text-white translate-x-px" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
                          <path d="M8 5v14l11-7z" />
                        </svg>
                      </div>
                    </div>
                  {/if}
                  {#if (hoveredImage === image || gallery.showGenerationTime) && image.generationTimeMs != null}
                    <div
                      class="absolute top-1.5 left-1.5 flex items-center gap-1 bg-black/65 text-white text-[10px] font-medium px-1.5 py-0.5 rounded backdrop-blur-sm pointer-events-none"
                      title={locale.t("generation.gen_time_label")}
                    >
                      <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 20 20" fill="currentColor">
                        <path fill-rule="evenodd" d="M10 18a8 8 0 100-16 8 8 0 000 16zm1-12a1 1 0 10-2 0v4a1 1 0 00.293.707l2.828 2.829a1 1 0 101.415-1.415L11 9.586V6z" clip-rule="evenodd"/>
                      </svg>
                      {formatGenerationTime(image.generationTimeMs, locale.current)}
                    </div>
                  {/if}
                </div>
              {/each}
              </div>
            </div>
          {/if}
        </div>
      {/if}
    {:else if activeTab === "prompts"}
      <!-- Prompt History & Favorites -->
      {#if sortedPromptHistory.length === 0}
        <div class="flex items-center justify-center h-full text-neutral-500 text-xs">
          <p>{locale.t('bottom_panel.no_prompts')}</p>
        </div>
      {:else}
        <div class="flex flex-col h-full">
          <div class="px-2 pt-1.5 pb-1 shrink-0 flex items-center gap-1.5">
            <input
              type="text"
              bind:value={promptSearch}
              placeholder={locale.t('bottom_panel.prompt_search_placeholder')}
              class="flex-1 min-w-0 bg-neutral-800 border border-neutral-700 rounded px-2.5 py-1 text-xs text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
            />
            <button
              type="button"
              aria-pressed={promptDiffEnabled}
              title={locale.t('bottom_panel.prompt_diff_tip')}
              onclick={() => (promptDiffEnabled = !promptDiffEnabled)}
              class="shrink-0 rounded border px-2 py-1 text-[11px] font-medium transition-colors {promptDiffEnabled
                ? 'border-indigo-500 bg-indigo-600/20 text-indigo-200'
                : 'border-neutral-700 bg-neutral-800 text-neutral-300 hover:border-neutral-500 hover:text-neutral-100'}"
            >
              {locale.t('bottom_panel.prompt_diff')}
            </button>
          </div>
          {#if filteredPromptHistory.length === 0}
            <div class="flex items-center justify-center flex-1 text-neutral-500 text-xs">
              <p>{locale.t('bottom_panel.no_prompt_results')}</p>
            </div>
          {:else}
            <div class="flex flex-col gap-2 flex-1 min-h-0 overflow-y-auto [scrollbar-gutter:stable] px-2 py-2">
              {#each filteredPromptHistory as entry (entry.id)}
                {@const diff = promptDiffEnabled ? promptDiffByEntryId.get(entry.id) : undefined}
                <div class="shrink-0 rounded-lg border bg-neutral-900/60 overflow-hidden {entry.favorite ? 'border-amber-500/40' : 'border-neutral-800 hover:border-neutral-700'} transition-colors">
              <button
                class="w-full text-left p-2.5"
                onclick={() => generation.applyPromptHistoryEntry(entry.id)}
                title={locale.t('bottom_panel.load_prompt')}
              >
                {#if diff?.hasPrev && diff.pos.tokens.length > 0}
                  <p class="text-[11px] leading-relaxed line-clamp-5">
                    {#each diff.pos.tokens as tok, idx (idx)}{#if idx > 0}{#if diff.pos.mode === "tags"}<span class="text-neutral-600">, </span>{:else}{" "}{/if}{/if}<span class={tok.kind === "add"
                      ? "rounded bg-emerald-500/15 px-0.5 text-emerald-300"
                      : tok.kind === "remove"
                        ? "rounded bg-rose-500/15 px-0.5 text-rose-300 line-through"
                        : "text-neutral-200"}>{tok.text}</span>{/each}
                  </p>
                {:else}
                  <p class="text-[11px] text-neutral-200 leading-relaxed line-clamp-4">{entry.positivePrompt || locale.t('bottom_panel.empty_prompt')}</p>
                {/if}
                {#if diff?.hasPrev && diff.neg?.changed}
                  <p class="text-[10px] mt-1 line-clamp-2">
                    <span class="text-neutral-500 mr-1">{locale.t('bottom_panel.neg_prefix')}</span>
                    {#each diff.neg.tokens as tok, idx (idx)}{#if idx > 0}{#if diff.neg.mode === "tags"}<span class="text-neutral-600">, </span>{:else}{" "}{/if}{/if}<span class={tok.kind === "add"
                      ? "rounded bg-emerald-500/15 px-0.5 text-emerald-300"
                      : tok.kind === "remove"
                        ? "rounded bg-rose-500/15 px-0.5 text-rose-300 line-through"
                        : "text-neutral-400"}>{tok.text}</span>{/each}
                  </p>
                {:else if entry.negativePrompt}
                  <p class="text-[10px] text-neutral-500 mt-1 line-clamp-1">{locale.t('bottom_panel.neg_prefix')} {entry.negativePrompt}</p>
                {/if}
              </button>
              <div class="px-2.5 pb-2 flex items-center justify-between gap-2 shrink-0">
                <div class="flex items-center gap-1.5 text-[10px] text-neutral-500">
                  <span>{historyLabel(entry.createdAt)}</span>
                  <span class="px-1 py-0.5 rounded bg-neutral-800 text-neutral-400">{entry.mode}</span>
                </div>
                <div class="flex items-center gap-1">
                  <button
                    class="px-1.5 py-0.5 text-[10px] rounded border transition-colors {entry.favorite ? 'border-amber-500 text-amber-300 bg-amber-500/10' : 'border-neutral-700 text-neutral-400 hover:border-neutral-500 hover:text-neutral-300'}"
                    onclick={() => generation.togglePromptFavorite(entry.id)}
                    title={entry.favorite ? locale.t('bottom_panel.unfavorite') : locale.t('bottom_panel.favorite')}
                  >
                    ★
                  </button>
                  <button
                    class="px-1.5 py-0.5 text-[10px] rounded border border-neutral-700 text-neutral-400 hover:border-red-500 hover:text-red-300 transition-colors"
                    onclick={() => generation.removePromptHistoryEntry(entry.id)}
                    title={locale.t('bottom_panel.remove')}
                  >
                    ×
                  </button>
                </div>
              </div>
            </div>
              {/each}
            </div>
          {/if}
        </div>
      {/if}
    {:else if activeTab === "wildcards"}
      <WildcardsPanel />
    {:else if activeTab === "characters"}
      <CharactersPanel />
    {:else if activeTab === "compare"}
      <CompareGrid />
    {:else if activeTab === "notes"}
      <div class="flex flex-col h-full p-2">
        <textarea
          value={notes.text}
          oninput={(e) => notes.setText((e.currentTarget as HTMLTextAreaElement).value)}
          onblur={() => notes.flush()}
          placeholder={locale.t('bottom_panel.notes_placeholder')}
          spellcheck="false"
          class="flex-1 min-h-0 w-full resize-none bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-xs leading-relaxed text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
        ></textarea>
      </div>
    {:else if activeTab === "styles"}
      <StyleManager />
    {:else if activeTab === "style_creator"}
      <StyleCreatorPanel />
    {:else if activeTab === "schedule"}
      <ScheduleBuilder />
    {:else if activeTab === "timeline"}
      <VideoTimelinePanel />
    {:else if activeTab === "artists"}
      {#if artistFavourites.count === 0}
        <div class="flex items-center justify-center h-full text-neutral-500 text-xs px-4 text-center">
          <p>{locale.t('bottom_panel.no_favourite_artists')}</p>
        </div>
      {:else}
        <div class="flex flex-col h-full">
          <div class="px-2 pt-1.5 pb-1 shrink-0 flex items-center gap-2">
            <input
              type="text"
              name="artist-favourite-search"
              bind:value={artistSearch}
              placeholder={locale.t('bottom_panel.artist_search_placeholder')}
              class="min-w-0 flex-1 bg-neutral-800 border border-neutral-700 rounded px-2.5 py-1 text-xs text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
            />
            <select
              bind:value={artistSort}
              class="shrink-0 rounded border border-neutral-700 bg-neutral-800 px-1.5 py-1 text-[10px] text-neutral-200 focus:outline-none focus:border-indigo-500"
              title={locale.t('bottom_panel.artist_sort_title')}
              aria-label={locale.t('bottom_panel.artist_sort_title')}
            >
              {#each FAVOURITE_SORTS as sort (sort)}
                <option value={sort}>{locale.t(`bottom_panel.artist_sort.${sort}`)}</option>
              {/each}
            </select>
            <select
              bind:value={artistGroup}
              class="shrink-0 rounded border border-neutral-700 bg-neutral-800 px-1.5 py-1 text-[10px] text-neutral-200 focus:outline-none focus:border-indigo-500"
              title={locale.t('bottom_panel.artist_group_title')}
              aria-label={locale.t('bottom_panel.artist_group_title')}
            >
              {#each FAVOURITE_GROUPS as group (group)}
                <option value={group}>{locale.t(`bottom_panel.artist_group.${group}`)}</option>
              {/each}
            </select>
            {#if artistStore && favouriteVariantCount >= 2}
              <div
                class="flex shrink-0 items-center gap-0.5 rounded border border-neutral-800 bg-neutral-900/50 p-0.5"
                role="group"
                aria-label={locale.t('artist_gallery.variant_label')}
              >
                {#each Array(favouriteVariantCount) as _, idx}
                  {@const n = idx + 1}
                  <button
                    type="button"
                    class="rounded px-1.5 py-0.5 text-[10px] transition-colors {artistStore.globalVariant === n ? 'bg-indigo-600 text-white' : 'text-neutral-400 hover:text-neutral-200'}"
                    onclick={() => artistStore.setGlobalVariant(n)}
                  >{locale.t('artist_gallery.variant_n', { n })}</button>
                {/each}
              </div>
            {/if}
            <div use:scrollCapture>
              <input
                type="range"
                min="72"
                max="200"
                bind:value={artistCardSize}
                class="w-16 h-4 accent-indigo-500 cursor-pointer"
                title={locale.t('bottom_panel.card_size')}
              />
            </div>
          </div>
          <!-- Category filter chips -->
          {#if artistFavourites.categories.length > 0}
            {@const counts = artistFavourites.countsByCategory}
            <div class="mx-2 mb-1 flex flex-wrap items-center gap-1 rounded-md border border-neutral-800 bg-neutral-900/50 p-1 shrink-0">
              <button
                type="button"
                class="rounded px-2 py-0.5 text-[10px] transition-colors {artistCategoryFilter === 'all' ? 'bg-indigo-600 text-white' : 'text-neutral-400 hover:text-neutral-200'}"
                onclick={() => artistCategoryFilter = 'all'}
              >{locale.t("artist_gallery.category_all_short", { count: String(artistFavourites.count) })}</button>
              <button
                type="button"
                class="rounded px-2 py-0.5 text-[10px] transition-colors {artistCategoryFilter === '__uncat' ? 'bg-indigo-600 text-white' : 'text-neutral-400 hover:text-neutral-200'}"
                onclick={() => artistCategoryFilter = '__uncat'}
              >{locale.t("artist_gallery.category_uncat_short", { count: String(counts[''] ?? 0) })}</button>
              {#each artistFavourites.categories as cat (cat.id)}
                <button
                  type="button"
                  class="flex items-center gap-1 rounded px-2 py-0.5 text-[10px] transition-colors {artistCategoryFilter === cat.id ? 'bg-indigo-600 text-white' : 'text-neutral-400 hover:text-neutral-200'}"
                  onclick={() => artistCategoryFilter = cat.id}
                  title={cat.name}
                >
                  <span class="h-2 w-2 rounded-full border border-neutral-700" style="background-color: {cat.color}" aria-hidden="true"></span>
                  <span class="max-w-24 truncate">{cat.name}</span>
                  <span class="text-neutral-500">({counts[cat.id] ?? 0})</span>
                </button>
              {/each}
            </div>
          {/if}
          {#if filteredFavouriteArtists.length === 0}
            <div class="flex items-center justify-center flex-1 text-neutral-500 text-xs">
              <p>{locale.t('bottom_panel.no_artist_results')}</p>
            </div>
          {:else}
            {#snippet artistCard(hit: ArtistSearchHit)}
              {@const thumb = artistThumbUrl(hit)}
              {@const favCat = artistFavourites.categoryOf(hit.slug)}
              <div
                role="button"
                tabindex="0"
                class="group relative flex flex-col rounded-lg border bg-neutral-900 cursor-pointer transition-colors focus:outline-none focus:ring-2 focus:ring-indigo-500 {isArtistInPrompt(hit.tag) ? 'border-amber-500/60 ring-1 ring-amber-500/20' : 'border-neutral-800 hover:border-indigo-500'}"
                onclick={() => applyArtistTag(hit)}
                oncontextmenu={(e) => { e.preventDefault(); artistMenu = { slug: hit.slug, x: e.clientX, y: e.clientY }; }}
                onkeydown={(e) => { if (e.target !== e.currentTarget) return; if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); applyArtistTag(hit); } }}
                title={locale.t('bottom_panel.apply_artist_tag', { tag: hit.tag })}
              >
                <div class="relative aspect-3/4 w-full overflow-hidden rounded-t-lg bg-neutral-800">
                  {#if thumb}
                    <img use:cachedSrc={thumb} alt={hit.tag} loading="lazy" decoding="async" class="h-full w-full object-cover" />
                  {:else}
                    <div class="flex h-full w-full items-center justify-center text-[10px] text-neutral-500">{locale.t("gallery.no_preview")}</div>
                  {/if}
                  <button
                    type="button"
                    class="absolute right-1 top-1 flex h-6 w-6 items-center justify-center rounded-full border border-neutral-700 bg-neutral-900/90 text-sm leading-none text-red-400 transition-colors hover:bg-neutral-800"
                    onclick={(e) => { e.stopPropagation(); artistFavourites.toggle(hit.slug); }}
                    aria-label={locale.t('bottom_panel.unfavorite')}
                    title={locale.t('bottom_panel.unfavorite')}
                  >♥</button>
                  {#if thumb && artistVariantCount(hit) >= 2}
                    <button
                      type="button"
                      class="absolute bottom-1 left-1 rounded border border-neutral-700 bg-neutral-900/90 px-1.5 py-0.5 text-[10px] text-neutral-200 opacity-0 transition-opacity group-hover:opacity-100 focus:opacity-100 hover:border-indigo-500"
                      onclick={(e) => flipArtistVariant(hit, e)}
                      aria-label={locale.t('artist_gallery.flip_variant_aria')}
                      title={locale.t('artist_gallery.flip_variant_aria')}
                    >⇄ {artistVariantOf(hit)}</button>
                  {/if}
                  {#if favCat}
                    <span
                      class="absolute left-1 top-1 h-3 w-3 rounded-full border border-black/40"
                      style="background-color: {favCat.color}"
                      title={favCat.name}
                      aria-label={locale.t("artist_gallery.category_aria", { name: favCat.name })}
                    ></span>
                  {/if}
                </div>
                <div class="px-2 py-1.5">
                  <div class="truncate text-xs text-red-400">{displayArtistTag(hit.tag)}</div>
                  {#if hit.postCount > 0}
                    <div class="text-[10px] text-neutral-500">{locale.formatInteger(hit.postCount)} {locale.t("artist_gallery.posts_suffix")}</div>
                  {/if}
                </div>
              </div>
            {/snippet}
            <div class="flex-1 min-h-0 overflow-y-auto [scrollbar-gutter:stable] px-2 py-2">
              {#each groupedFavouriteArtists as group (group.key)}
                {@const collapsed = artistGroup !== 'none' && artistCollapsed.includes(artistGroupCollapseKey(group.key))}
                {#if artistGroup !== 'none'}
                  <button
                    type="button"
                    class="mb-1 flex w-full items-center gap-1.5 rounded px-1 py-0.5 text-left text-[11px] text-neutral-300 transition-colors hover:bg-neutral-800/60 {group === groupedFavouriteArtists[0] ? '' : 'mt-2'}"
                    onclick={() => toggleArtistGroup(group.key)}
                    aria-expanded={!collapsed}
                  >
                    <span class="w-2.5 text-[9px] text-neutral-500" aria-hidden="true">{collapsed ? '▸' : '▾'}</span>
                    {#if group.category}
                      <span class="h-2 w-2 shrink-0 rounded-full border border-neutral-700" style="background-color: {group.category.color}" aria-hidden="true"></span>
                      <span class="truncate">{group.category.name}</span>
                    {:else if group.key === UNCATEGORISED_GROUP}
                      <span class="truncate">{locale.t('artist_gallery.cat_uncategorised')}</span>
                    {:else}
                      <span class="truncate">{group.key}</span>
                    {/if}
                    <span class="text-neutral-500 tabular-nums">({group.hits.length})</span>
                  </button>
                {/if}
                {#if !collapsed}
                  <div
                    class="grid gap-2"
                    style="grid-template-columns: repeat(auto-fill, minmax(min({artistCardSize}px, 100%), 1fr)); align-content: start;"
                  >
                    {#each group.hits as hit (hit.slug)}
                      {@render artistCard(hit)}
                    {/each}
                  </div>
                {/if}
              {/each}
            </div>
          {/if}
        </div>
      {/if}
    {/if}
  </div>
  {/if}
</div>

<ContextMenu
  items={artistMenuItems}
  x={artistMenu?.x ?? 0}
  y={artistMenu?.y ?? 0}
  visible={artistMenu !== null}
  onclose={() => (artistMenu = null)}
/>

{#if showArtistFavouritesManager}
  <FavouritesManager onclose={() => (showArtistFavouritesManager = false)} client={artistStore?.client} />
{/if}

{#if hoveredImage && actionBarPos}
  {@const image = hoveredImage}
  <!-- Refine / img2img / inpaint / copy operate on still frames only, so they
       are hidden for video outputs; Save As and Delete work for both. -->
  {@const isVideo = isVideoImage(image)}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    use:portal
    class="fixed z-[9999] flex justify-center pointer-events-auto animate-[actionBarBounce_0.35s_ease-out]"
    style="left: {actionBarPos.x}px; top: {actionBarPos.y + 4}px; transform: translateX(-50%);"
    onmouseenter={cancelHideActionBar}
    onmouseleave={scheduleHideActionBar}
    out:actionBarOut
  >
    <div class="flex items-center gap-0.5 px-1.5 py-1 rounded-lg bg-neutral-900/95 border border-neutral-700/80 shadow-lg shadow-black/40 backdrop-blur-sm">
      {#if isVideo}
        <!-- no still-image actions -->
      {:else if !image.is_upscaled}
        <button
          class="w-6 h-6 flex items-center justify-center rounded-md hover:bg-neutral-700/80 text-neutral-300 hover:text-white transition-colors"
          title={locale.t('bottom_panel.upscale')}
          onclick={() => onupscale(image)}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/><line x1="11" y1="8" x2="11" y2="14"/><line x1="8" y1="11" x2="14" y2="11"/></svg>
        </button>
        <button
          class="w-6 h-6 flex items-center justify-center rounded-md hover:bg-neutral-700/80 text-neutral-300 hover:text-white transition-colors"
          title={locale.t('gallery.send_to_img2img')}
          onclick={() => onrefine(image)}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/></svg>
        </button>
      {:else}
        <button
          class="w-6 h-6 flex items-center justify-center rounded-md text-neutral-300 opacity-50 pointer-events-none"
          title={locale.t('bottom_panel.upscale')}
          disabled
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/><line x1="11" y1="8" x2="11" y2="14"/><line x1="8" y1="11" x2="14" y2="11"/></svg>
        </button>
        <button
          class="w-6 h-6 flex items-center justify-center rounded-md text-neutral-300 opacity-50 pointer-events-none"
          title={locale.t('gallery.send_to_img2img')}
          disabled
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/></svg>
        </button>
      {/if}
      {#if !isVideo}
        <button
          class="w-6 h-6 flex items-center justify-center rounded-md hover:bg-neutral-700/80 text-neutral-300 hover:text-white transition-colors"
          title={locale.t('bottom_panel.inpaint')}
          onclick={() => oninpaint(image)}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 19l7-7 3 3-7 7-3-3z"/><path d="M18 13l-1.5-7.5L2 2l3.5 14.5L13 18l5-5z"/><path d="M2 2l7.586 7.586"/><circle cx="11" cy="11" r="2"/></svg>
        </button>
        <button
          class="w-6 h-6 flex items-center justify-center rounded-md hover:bg-neutral-700/80 text-neutral-300 hover:text-white transition-colors"
          title={locale.t('gallery.make_video')}
          onclick={() => makeVideoFromImage(image)}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="2" width="20" height="20" rx="2.18" ry="2.18"/><line x1="7" y1="2" x2="7" y2="22"/><line x1="17" y1="2" x2="17" y2="22"/><line x1="2" y1="12" x2="22" y2="12"/><line x1="2" y1="7" x2="7" y2="7"/><line x1="2" y1="17" x2="7" y2="17"/><line x1="17" y1="17" x2="22" y2="17"/><line x1="17" y1="7" x2="22" y2="7"/></svg>
        </button>
        <button
          class="w-6 h-6 flex items-center justify-center rounded-md hover:bg-neutral-700/80 text-neutral-300 hover:text-white transition-colors"
          title={locale.t('gallery.add_video_reference')}
          onclick={() => addImageAsVideoReference(image)}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="12 2 2 7 12 12 22 7 12 2"/><polyline points="2 17 12 22 22 17"/><polyline points="2 12 12 17 22 12"/></svg>
        </button>
        <div class="w-px h-4 bg-neutral-700/60"></div>
      {/if}
      <button
        class="w-6 h-6 flex items-center justify-center rounded-md hover:bg-neutral-700/80 text-neutral-300 hover:text-white transition-colors disabled:opacity-50 disabled:pointer-events-none"
        title={locale.t(isVideo ? 'gallery.save_video_as' : 'bottom_panel.save_as')}
        disabled={gallery.saving}
        onclick={() => gallery.saveImageAs(image)}
      >
        <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>
      </button>
      {#if !isVideo}
        <button
          class="w-6 h-6 flex items-center justify-center rounded-md hover:bg-neutral-700/80 text-neutral-300 hover:text-white transition-colors"
          title={locale.t('bottom_panel.copy')}
          onclick={() => gallery.copyToClipboard(image)}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="13" height="13" rx="2" ry="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>
        </button>
      {/if}
      <div class="w-px h-4 bg-neutral-700/60"></div>
      <button
        class="w-6 h-6 flex items-center justify-center rounded-md hover:bg-red-600/80 text-neutral-400 hover:text-red-200 transition-colors"
        title={locale.t('bottom_panel.delete')}
        onclick={() => deleteHoveredImage(image)}
      >
        <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="3 6 5 6 21 6"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/></svg>
      </button>
    </div>
  </div>
{/if}
