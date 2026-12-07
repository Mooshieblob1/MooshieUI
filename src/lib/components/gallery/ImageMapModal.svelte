<script lang="ts">
  import { portal } from "../../utils/portal.js";
  import { gallery, isVideoImage, thumbnailUrl } from "../../stores/gallery.svelte.js";
  import { semantic } from "../../stores/semantic.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import {
    filterMapPointsByCluster,
    hitTestMapPoint,
    projectMapPoint,
    zoomAtCursor,
    type MapViewport,
  } from "../../utils/semanticGallery.js";
  import type {
    OutputImage,
    SemanticCluster,
    SemanticMapPoint,
  } from "../../types/index.js";

  interface Props {
    onFindSimilar?: (image: OutputImage) => void;
  }

  let { onFindSimilar }: Props = $props();

  let canvasEl = $state<HTMLCanvasElement | null>(null);
  let containerEl = $state<HTMLDivElement | null>(null);

  let viewport = $state<MapViewport>({
    width: 800,
    height: 540,
    panX: 0,
    panY: 0,
    zoom: 1,
  });

  let activeClusterId = $state<number | null>(null);
  let hoveredPoint = $state<SemanticMapPoint | null>(null);
  let hoverPos = $state<{ x: number; y: number }>({ x: 0, y: 0 });
  let isDragging = $state(false);

  // Non-reactive caches for smooth 60fps canvas rendering without Svelte loop overhead.
  const thumbCache = new Map<string, HTMLImageElement | "loading" | "error">();
  const resolvedUrlCache = new Map<string, string>();
  let rafPending = false;
  let inFlightLoads = 0;

  // Pointer tracking for pan + pinch-to-zoom.
  const activePointers = new Map<number, { x: number; y: number }>();
  let dragStartPointer: { x: number; y: number; panX: number; panY: number; moved: boolean } | null =
    null;
  let pinchStartDist: number | null = null;

  const imagesByKey = $derived.by(() => {
    const map = new Map<string, OutputImage>();
    for (const img of gallery.images) {
      if (img.linked_folder || isVideoImage(img)) continue;
      const key = (img.gallery_filename ?? img.filename).replace(/\\/g, "/");
      map.set(key, img);
    }
    return map;
  });

  const clustersById = $derived.by(() => {
    const map = new Map<number, SemanticCluster>();
    for (const c of semantic.imageMap?.clusters ?? []) {
      map.set(c.id, c);
    }
    return map;
  });

  const visiblePoints = $derived.by(() =>
    filterMapPointsByCluster(semantic.imageMap?.points ?? [], activeClusterId),
  );

  const hoveredImage = $derived.by(() => {
    if (!hoveredPoint) return null;
    return imagesByKey.get(hoveredPoint.path) ?? null;
  });

  const hoveredCluster = $derived.by(() => {
    if (!hoveredPoint) return null;
    return clustersById.get(hoveredPoint.cluster_id) ?? null;
  });

  const hoveredThumbSrc = $derived.by(() => {
    if (!hoveredPoint) return null;
    if (hoveredImage && gallery.shouldBlur(hoveredImage)) return null;
    return hoveredImage?.thumbnailUrl ?? resolvedUrlCache.get(hoveredPoint.path) ?? null;
  });

  function scheduleDraw() {
    if (rafPending) return;
    rafPending = true;
    requestAnimationFrame(() => {
      rafPending = false;
      drawCanvas();
    });
  }

  function requestThumbnail(path: string) {
    const existing = thumbCache.get(path);
    if (existing !== undefined || inFlightLoads >= 16) return;
    thumbCache.set(path, "loading");
    inFlightLoads += 1;

    const loadUrl = (src: string) => {
      resolvedUrlCache.set(path, src);
      const el = new Image();
      el.onload = () => {
        inFlightLoads = Math.max(0, inFlightLoads - 1);
        thumbCache.set(path, el);
        scheduleDraw();
      };
      el.onerror = () => {
        inFlightLoads = Math.max(0, inFlightLoads - 1);
        thumbCache.set(path, "error");
      };
      el.src = src;
    };

    const cachedSrc = imagesByKey.get(path)?.thumbnailUrl ?? resolvedUrlCache.get(path);
    if (cachedSrc) {
      loadUrl(cachedSrc);
    } else {
      void thumbnailUrl(path)
        .then(loadUrl)
        .catch(() => {
          inFlightLoads = Math.max(0, inFlightLoads - 1);
          thumbCache.set(path, "error");
        });
    }
  }

  function dotRadiusFor(totalCount: number, zoom: number): number {
    const densityScale = totalCount > 600 ? 0.72 : totalCount > 250 ? 0.85 : 1;
    const raw = (8 + Math.sqrt(Math.max(0.2, zoom)) * 5) * densityScale;
    return Math.max(5, Math.min(28, raw));
  }

  function drawCanvas() {
    const canvas = canvasEl;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const w = Math.max(1, viewport.width);
    const h = Math.max(1, viewport.height);
    const pixelW = Math.round(w * dpr);
    const pixelH = Math.round(h * dpr);
    if (canvas.width !== pixelW || canvas.height !== pixelH) {
      canvas.width = pixelW;
      canvas.height = pixelH;
    }

    ctx.save();
    ctx.scale(dpr, dpr);
    ctx.clearRect(0, 0, w, h);

    // Subtle grid backdrop.
    ctx.strokeStyle = "rgba(255, 255, 255, 0.04)";
    ctx.lineWidth = 1;
    const step = 48;
    const offsetX = ((w / 2 + viewport.panX) % step + step) % step;
    const offsetY = ((h / 2 + viewport.panY) % step + step) % step;
    ctx.beginPath();
    for (let x = offsetX; x < w; x += step) {
      ctx.moveTo(x, 0);
      ctx.lineTo(x, h);
    }
    for (let y = offsetY; y < h; y += step) {
      ctx.moveTo(0, y);
      ctx.lineTo(w, y);
    }
    ctx.stroke();

    const pts = visiblePoints;
    const radius = dotRadiusFor(pts.length, viewport.zoom);
    const hoveredPath = hoveredPoint?.path ?? null;
    let hoveredProjected: { pt: SemanticMapPoint; cx: number; cy: number } | null = null;

    // Accumulate cluster screen centroids for subtle cluster labels.
    const clusterSums = new Map<number, { sx: number; sy: number; count: number }>();

    for (const pt of pts) {
      const { cx, cy } = projectMapPoint(pt.x, pt.y, viewport);
      const cAgg = clusterSums.get(pt.cluster_id) ?? { sx: 0, sy: 0, count: 0 };
      cAgg.sx += cx;
      cAgg.sy += cy;
      cAgg.count += 1;
      clusterSums.set(pt.cluster_id, cAgg);

      if (cx < -radius * 2 || cx > w + radius * 2 || cy < -radius * 2 || cy > h + radius * 2) {
        continue;
      }

      if (pt.path === hoveredPath) {
        hoveredProjected = { pt, cx, cy };
        continue;
      }

      const color = clustersById.get(pt.cluster_id)?.color ?? "#6366f1";
      const imgEntry = imagesByKey.get(pt.path);
      const blurred = imgEntry ? gallery.shouldBlur(imgEntry) : false;

      if (!blurred) {
        const cached = thumbCache.get(pt.path);
        if (cached === undefined) {
          requestThumbnail(pt.path);
        } else if (cached instanceof HTMLImageElement) {
          ctx.save();
          ctx.beginPath();
          ctx.arc(cx, cy, radius - 1.5, 0, Math.PI * 2);
          ctx.clip();
          const aspect = cached.naturalWidth / Math.max(1, cached.naturalHeight);
          let dw = radius * 2;
          let dh = radius * 2;
          if (aspect > 1) dw = dh * aspect;
          else dh = dw / aspect;
          ctx.drawImage(cached, cx - dw / 2, cy - dh / 2, dw, dh);
          ctx.restore();
        } else {
          ctx.beginPath();
          ctx.arc(cx, cy, radius - 1.5, 0, Math.PI * 2);
          ctx.fillStyle = "rgba(38, 38, 38, 0.9)";
          ctx.fill();
        }
      } else {
        ctx.beginPath();
        ctx.arc(cx, cy, radius - 1.5, 0, Math.PI * 2);
        ctx.fillStyle = "rgba(30, 30, 30, 0.95)";
        ctx.fill();
      }

      ctx.beginPath();
      ctx.arc(cx, cy, radius, 0, Math.PI * 2);
      ctx.strokeStyle = color;
      ctx.lineWidth = 2;
      ctx.stroke();
    }

    // Draw cluster centroid labels subtly when all clusters or single cluster shown.
    ctx.font = "600 11px ui-sans-serif, system-ui, sans-serif";
    ctx.textBaseline = "middle";
    ctx.textAlign = "center";
    for (const [cid, agg] of clusterSums.entries()) {
      const cluster = clustersById.get(cid);
      if (!cluster || agg.count === 0) continue;
      const mx = agg.sx / agg.count;
      const my = agg.sy / agg.count - Math.max(18, radius + 12);
      if (mx < -80 || mx > w + 80 || my < -24 || my > h + 24) continue;
      const label = cluster.label;
      const textW = Math.min(180, ctx.measureText(label).width + 14);
      ctx.fillStyle = "rgba(15, 15, 18, 0.78)";
      ctx.beginPath();
      ctx.roundRect(mx - textW / 2, my - 10, textW, 20, 999);
      ctx.fill();
      ctx.strokeStyle = cluster.color;
      ctx.lineWidth = 1;
      ctx.stroke();
      ctx.fillStyle = "#e5e5e5";
      ctx.fillText(label, mx, my, textW - 10);
    }

    // Draw hovered point last so it stands out on top.
    if (hoveredProjected) {
      const { pt, cx, cy } = hoveredProjected;
      const hr = radius + 4;
      const color = clustersById.get(pt.cluster_id)?.color ?? "#6366f1";
      const imgEntry = imagesByKey.get(pt.path);
      const blurred = imgEntry ? gallery.shouldBlur(imgEntry) : false;
      const cached = !blurred ? thumbCache.get(pt.path) : undefined;

      ctx.beginPath();
      ctx.arc(cx, cy, hr + 3, 0, Math.PI * 2);
      ctx.fillStyle = "rgba(255, 255, 255, 0.2)";
      ctx.fill();

      if (cached instanceof HTMLImageElement) {
        ctx.save();
        ctx.beginPath();
        ctx.arc(cx, cy, hr - 1.5, 0, Math.PI * 2);
        ctx.clip();
        const aspect = cached.naturalWidth / Math.max(1, cached.naturalHeight);
        let dw = hr * 2;
        let dh = hr * 2;
        if (aspect > 1) dw = dh * aspect;
        else dh = dw / aspect;
        ctx.drawImage(cached, cx - dw / 2, cy - dh / 2, dw, dh);
        ctx.restore();
      } else {
        ctx.beginPath();
        ctx.arc(cx, cy, hr - 1.5, 0, Math.PI * 2);
        ctx.fillStyle = color;
        ctx.fill();
      }

      ctx.beginPath();
      ctx.arc(cx, cy, hr, 0, Math.PI * 2);
      ctx.strokeStyle = "#ffffff";
      ctx.lineWidth = 2.5;
      ctx.stroke();
    }

    ctx.restore();
  }

  $effect(() => {
    if (!semantic.imageMapOpen || !containerEl) return;
    const obs = new ResizeObserver((entries) => {
      const rect = entries[0]?.contentRect;
      if (!rect) return;
      viewport = {
        ...viewport,
        width: Math.max(240, Math.floor(rect.width)),
        height: Math.max(200, Math.floor(rect.height)),
      };
      scheduleDraw();
    });
    obs.observe(containerEl);
    return () => obs.disconnect();
  });

  $effect(() => {
    if (!semantic.imageMapOpen || !canvasEl) return;
    const el = canvasEl;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const rect = el.getBoundingClientRect();
      const cx = e.clientX - rect.left;
      const cy = e.clientY - rect.top;
      const factor = e.deltaY < 0 ? 1.18 : 1 / 1.18;
      viewport = zoomAtCursor(viewport, cx, cy, factor);
      updateHoverAt(cx, cy);
      scheduleDraw();
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  });

  $effect(() => {
    // Redraw when data, cluster filter, hover, or blur preference changes.
    void visiblePoints;
    void activeClusterId;
    void hoveredPoint;
    void gallery.blurNsfw;
    if (semantic.imageMapOpen) {
      scheduleDraw();
    }
  });

  function resetView() {
    viewport = { ...viewport, panX: 0, panY: 0, zoom: 1 };
    scheduleDraw();
  }

  function zoomBy(factor: number) {
    viewport = zoomAtCursor(viewport, viewport.width / 2, viewport.height / 2, factor);
    scheduleDraw();
  }

  function updateHoverAt(cx: number, cy: number) {
    const pts = visiblePoints;
    const radius = dotRadiusFor(pts.length, viewport.zoom) + 3;
    hoveredPoint = hitTestMapPoint(pts, viewport, cx, cy, radius, activeClusterId);
    hoverPos = { x: cx, y: cy };
  }

  function handlePointerDown(e: PointerEvent) {
    const el = canvasEl;
    if (!el) return;
    el.setPointerCapture(e.pointerId);
    const rect = el.getBoundingClientRect();
    const x = e.clientX - rect.left;
    const y = e.clientY - rect.top;
    activePointers.set(e.pointerId, { x, y });

    if (activePointers.size === 1) {
      dragStartPointer = {
        x,
        y,
        panX: viewport.panX,
        panY: viewport.panY,
        moved: false,
      };
      isDragging = false;
      pinchStartDist = null;
    } else if (activePointers.size === 2) {
      dragStartPointer = null;
      const pts = [...activePointers.values()];
      pinchStartDist = Math.hypot(pts[1].x - pts[0].x, pts[1].y - pts[0].y);
    }
  }

  function handlePointerMove(e: PointerEvent) {
    const el = canvasEl;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const x = e.clientX - rect.left;
    const y = e.clientY - rect.top;

    if (activePointers.has(e.pointerId)) {
      activePointers.set(e.pointerId, { x, y });
    }

    if (activePointers.size === 2 && pinchStartDist && pinchStartDist > 0) {
      const pts = [...activePointers.values()];
      const dist = Math.hypot(pts[1].x - pts[0].x, pts[1].y - pts[0].y);
      const midX = (pts[0].x + pts[1].x) / 2;
      const midY = (pts[0].y + pts[1].y) / 2;
      const factor = dist / pinchStartDist;
      pinchStartDist = dist;
      if (Number.isFinite(factor) && factor > 0.1) {
        viewport = zoomAtCursor(viewport, midX, midY, factor);
        scheduleDraw();
      }
      return;
    }

    if (dragStartPointer) {
      const dx = x - dragStartPointer.x;
      const dy = y - dragStartPointer.y;
      if (!dragStartPointer.moved && Math.hypot(dx, dy) > 4) {
        dragStartPointer.moved = true;
        isDragging = true;
        hoveredPoint = null;
      }
      if (dragStartPointer.moved) {
        viewport = {
          ...viewport,
          panX: dragStartPointer.panX + dx,
          panY: dragStartPointer.panY + dy,
        };
        scheduleDraw();
        return;
      }
    }

    updateHoverAt(x, y);
  }

  function handlePointerUp(e: PointerEvent) {
    const el = canvasEl;
    if (el && el.hasPointerCapture(e.pointerId)) {
      el.releasePointerCapture(e.pointerId);
    }
    const rect = el?.getBoundingClientRect();
    const x = rect ? e.clientX - rect.left : 0;
    const y = rect ? e.clientY - rect.top : 0;

    const wasClick =
      activePointers.size <= 1 && dragStartPointer !== null && !dragStartPointer.moved;
    activePointers.delete(e.pointerId);
    if (activePointers.size < 2) {
      pinchStartDist = null;
    }
    if (activePointers.size === 0) {
      dragStartPointer = null;
      isDragging = false;
    }

    if (wasClick) {
      const pts = visiblePoints;
      const radius = dotRadiusFor(pts.length, viewport.zoom) + 3;
      const hit = hitTestMapPoint(pts, viewport, x, y, radius, activeClusterId);
      if (hit) {
        const img = imagesByKey.get(hit.path);
        if (img) {
          if (e.shiftKey && onFindSimilar) {
            semantic.closeImageMap();
            onFindSimilar(img);
          } else {
            semantic.closeImageMap();
            void gallery.openLightbox(img);
          }
        }
      }
    }
  }

  function handlePointerCancel(e: PointerEvent) {
    activePointers.delete(e.pointerId);
    if (activePointers.size === 0) {
      dragStartPointer = null;
      isDragging = false;
      pinchStartDist = null;
    }
  }

  function handleKeydown(e: KeyboardEvent) {
    if (!semantic.imageMapOpen) return;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      semantic.closeImageMap();
    }
  }

  function promptSnippet(img: OutputImage | null): string {
    const text = img?.metadata?.positive_prompt?.trim();
    if (!text) return "";
    return text.length > 140 ? `${text.slice(0, 140)}...` : text;
  }

  function formatMb(bytes: number): string {
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  }
</script>

<svelte:window onkeydown={handleKeydown} />

{#if semantic.imageMapOpen}
  <div
    use:portal
    class="fixed inset-0 z-50 bg-black/80 backdrop-blur-sm flex items-center justify-center p-3 sm:p-5"
    role="dialog"
    aria-modal="true"
    aria-label={locale.t("gallery.map.title")}
    tabindex="-1"
    onclick={(e) => {
      if (e.target === e.currentTarget) semantic.closeImageMap();
    }}
    onkeydown={(e) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        semantic.closeImageMap();
      }
    }}
  >
    <div class="w-full max-w-6xl h-[88vh] bg-neutral-900 border border-neutral-800 rounded-2xl shadow-2xl flex flex-col overflow-hidden">
      <!-- Header -->
      <div class="flex items-center justify-between gap-3 px-4 py-3 border-b border-neutral-800 shrink-0">
        <div class="min-w-0">
          <div class="flex items-center gap-2">
            <h2 class="text-sm font-semibold text-neutral-100 truncate">
              {locale.t("gallery.map.title")}
            </h2>
            {#if semantic.imageMap}
              <span class="text-xs px-2 py-0.5 rounded-full bg-neutral-800 text-neutral-400">
                {locale.t("gallery.map.point_count", { count: visiblePoints.length })}
              </span>
            {/if}
          </div>
          <p class="text-xs text-neutral-400 truncate mt-0.5">
            {locale.t("gallery.map.subtitle")}
          </p>
        </div>

        <div class="flex items-center gap-2 shrink-0">
          {#if semantic.status?.model_installed}
            {#if semantic.status.indexing}
              <div class="flex items-center gap-2 text-xs text-indigo-300 bg-indigo-500/10 border border-indigo-500/30 rounded-lg px-2.5 py-1">
                <span>
                  {locale.t("gallery.semantic.indexing_progress", {
                    done: semantic.indexProgress?.done ?? semantic.status.indexed_count,
                    total: semantic.indexProgress?.total ?? semantic.status.total_count,
                  })}
                </span>
                <button
                  type="button"
                  onclick={() => void semantic.cancelIndex()}
                  class="text-neutral-300 hover:text-white underline"
                >
                  {locale.t("common.cancel")}
                </button>
              </div>
            {:else if semantic.status.indexed_count < semantic.status.total_count}
              <button
                type="button"
                onclick={() => void semantic.startIndex()}
                class="px-2.5 py-1 rounded-lg text-xs font-medium bg-indigo-600 hover:bg-indigo-500 text-white transition-colors"
              >
                {locale.t("gallery.semantic.index_remaining", {
                  count: semantic.status.total_count - semantic.status.indexed_count,
                })}
              </button>
            {/if}
          {/if}

          <button
            type="button"
            onclick={() => semantic.closeImageMap()}
            class="w-8 h-8 flex items-center justify-center rounded-lg border border-neutral-700 text-neutral-400 hover:text-neutral-100 hover:border-neutral-500 transition-colors"
            aria-label={locale.t("common.close")}
            title={locale.t("common.close")}
          >
            &times;
          </button>
        </div>
      </div>

      <!-- Cluster filter chips -->
      {#if semantic.imageMap && semantic.imageMap.clusters.length > 0}
        <div class="flex items-center gap-1.5 px-4 py-2 border-b border-neutral-800/80 overflow-x-auto shrink-0 bg-neutral-900/60">
          <button
            type="button"
            onclick={() => {
              activeClusterId = null;
              hoveredPoint = null;
            }}
            class="shrink-0 px-2.5 py-1 rounded-full text-xs border transition-colors {activeClusterId === null
              ? 'border-indigo-500 bg-indigo-500/20 text-indigo-200'
              : 'border-neutral-700 bg-neutral-800/60 text-neutral-300 hover:border-neutral-500'}"
          >
            {locale.t("gallery.map.all_clusters")} ({semantic.imageMap.points.length})
          </button>
          {#each semantic.imageMap.clusters as cluster (cluster.id)}
            <button
              type="button"
              onclick={() => {
                activeClusterId = activeClusterId === cluster.id ? null : cluster.id;
                hoveredPoint = null;
              }}
              class="shrink-0 inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full text-xs border transition-colors {activeClusterId === cluster.id
                ? 'border-indigo-400 bg-neutral-800 text-neutral-100'
                : 'border-neutral-700 bg-neutral-800/40 text-neutral-300 hover:border-neutral-500'}"
            >
              <span
                class="w-2.5 h-2.5 rounded-full shrink-0"
                style="background-color: {cluster.color};"
              ></span>
              <span class="truncate max-w-44">{cluster.label}</span>
              <span class="text-neutral-500">({cluster.count})</span>
            </button>
          {/each}
        </div>
      {/if}

      <!-- Main canvas / setup area -->
      <div
        bind:this={containerEl}
        class="relative flex-1 min-h-0 bg-neutral-950 overflow-hidden select-none"
      >
        {#if !semantic.status || semantic.statusLoading && !semantic.imageMap}
          <div class="absolute inset-0 flex items-center justify-center text-sm text-neutral-400">
            {locale.t("common.loading")}
          </div>
        {:else if !semantic.status.model_installed}
          <div class="absolute inset-0 flex items-center justify-center p-6">
            <div class="max-w-md w-full rounded-xl border border-neutral-800 bg-neutral-900 p-5 text-center space-y-3">
              <h3 class="text-sm font-semibold text-neutral-100">
                {locale.t("gallery.semantic.setup_title")}
              </h3>
              <p class="text-xs text-neutral-400">
                {locale.t("gallery.semantic.setup_description")}
              </p>
              {#if semantic.downloading && semantic.downloadProgress}
                <div class="space-y-1.5">
                  <div class="w-full h-2 rounded-full bg-neutral-800 overflow-hidden">
                    <div
                      class="h-full bg-indigo-500 transition-all"
                      style="width: {Math.min(100, semantic.downloadProgress.percent).toFixed(1)}%;"
                    ></div>
                  </div>
                  <p class="text-xs text-neutral-400">
                    {locale.t("gallery.semantic.downloading_progress", {
                      percent: Math.round(semantic.downloadProgress.percent),
                      downloaded: formatMb(semantic.downloadProgress.downloaded),
                      total: formatMb(semantic.downloadProgress.total),
                    })}
                  </p>
                </div>
              {:else}
                <button
                  type="button"
                  onclick={() => void semantic.downloadModel()}
                  class="px-4 py-2 rounded-lg text-xs font-medium bg-indigo-600 hover:bg-indigo-500 text-white transition-colors"
                >
                  {locale.t("gallery.semantic.download_model")}
                </button>
              {/if}
              {#if semantic.error}
                <p class="text-xs text-red-400">{semantic.error}</p>
              {/if}
            </div>
          </div>
        {:else if semantic.status.indexed_count === 0 && (!semantic.imageMap || semantic.imageMap.points.length === 0)}
          <div class="absolute inset-0 flex items-center justify-center p-6">
            <div class="max-w-md w-full rounded-xl border border-neutral-800 bg-neutral-900 p-5 text-center space-y-3">
              <h3 class="text-sm font-semibold text-neutral-100">
                {locale.t("gallery.map.empty_title")}
              </h3>
              <p class="text-xs text-neutral-400">
                {locale.t("gallery.map.empty_description", { count: semantic.status.total_count })}
              </p>
              {#if semantic.status.indexing}
                <div class="space-y-2">
                  <div class="w-full h-2 rounded-full bg-neutral-800 overflow-hidden">
                    <div
                      class="h-full bg-indigo-500 transition-all"
                      style="width: {((semantic.indexProgress?.done ?? semantic.status.indexed_count) / Math.max(1, semantic.indexProgress?.total ?? semantic.status.total_count) * 100).toFixed(1)}%;"
                    ></div>
                  </div>
                  <div class="flex items-center justify-center gap-3 text-xs text-neutral-400">
                    <span>
                      {locale.t("gallery.semantic.indexing_progress", {
                        done: semantic.indexProgress?.done ?? semantic.status.indexed_count,
                        total: semantic.indexProgress?.total ?? semantic.status.total_count,
                      })}
                    </span>
                    <button
                      type="button"
                      onclick={() => void semantic.cancelIndex()}
                      class="underline hover:text-white"
                    >
                      {locale.t("common.cancel")}
                    </button>
                  </div>
                </div>
              {:else if semantic.status.total_count > 0}
                <button
                  type="button"
                  onclick={() => void semantic.startIndex()}
                  class="px-4 py-2 rounded-lg text-xs font-medium bg-indigo-600 hover:bg-indigo-500 text-white transition-colors"
                >
                  {locale.t("gallery.semantic.index_images", { count: semantic.status.total_count })}
                </button>
              {/if}
            </div>
          </div>
        {:else}
          <canvas
            bind:this={canvasEl}
            class="w-full h-full block touch-none {isDragging ? 'cursor-grabbing' : hoveredPoint ? 'cursor-pointer' : 'cursor-grab'}"
            role="img"
            aria-label={locale.t("gallery.map.canvas_label")}
            onpointerdown={handlePointerDown}
            onpointermove={handlePointerMove}
            onpointerup={handlePointerUp}
            onpointercancel={handlePointerCancel}
            onpointerleave={() => {
              if (!isDragging) hoveredPoint = null;
            }}
          ></canvas>

          {#if semantic.imageMapLoading}
            <div class="absolute top-3 left-3 px-3 py-1.5 rounded-lg bg-neutral-900/90 border border-neutral-800 text-xs text-neutral-300">
              {locale.t("common.loading")}
            </div>
          {/if}

          {#if semantic.imageMapError}
            <div class="absolute top-3 left-3 px-3 py-1.5 rounded-lg bg-red-950/90 border border-red-800 text-xs text-red-200">
              {semantic.imageMapError}
            </div>
          {/if}

          <!-- Zoom controls -->
          <div class="absolute bottom-3 right-3 flex items-center gap-1 rounded-xl border border-neutral-800 bg-neutral-900/90 p-1 shadow-lg">
            <button
              type="button"
              onclick={() => zoomBy(1 / 1.3)}
              class="w-7 h-7 rounded-lg text-sm text-neutral-300 hover:bg-neutral-800 hover:text-white transition-colors"
              title={locale.t("gallery.map.zoom_out")}
              aria-label={locale.t("gallery.map.zoom_out")}
            >
              -
            </button>
            <button
              type="button"
              onclick={resetView}
              class="px-2 h-7 rounded-lg text-xs text-neutral-300 hover:bg-neutral-800 hover:text-white transition-colors"
              title={locale.t("gallery.map.reset_view")}
            >
              {Math.round(viewport.zoom * 100)}%
            </button>
            <button
              type="button"
              onclick={() => zoomBy(1.3)}
              class="w-7 h-7 rounded-lg text-sm text-neutral-300 hover:bg-neutral-800 hover:text-white transition-colors"
              title={locale.t("gallery.map.zoom_in")}
              aria-label={locale.t("gallery.map.zoom_in")}
            >
              +
            </button>
          </div>

          <!-- Hover preview card -->
          {#if hoveredPoint && !isDragging}
            {@const cardLeft = hoverPos.x + 280 > viewport.width ? Math.max(12, hoverPos.x - 270) : hoverPos.x + 18}
            {@const cardTop = hoverPos.y + 220 > viewport.height ? Math.max(12, hoverPos.y - 210) : hoverPos.y + 18}
            <div
              class="pointer-events-none absolute w-64 rounded-xl border border-neutral-700 bg-neutral-900/95 p-2.5 shadow-2xl space-y-2"
              style="left: {cardLeft}px; top: {cardTop}px;"
            >
              <div class="relative w-full aspect-square rounded-lg overflow-hidden bg-neutral-950 border border-neutral-800 flex items-center justify-center">
                {#if hoveredImage && gallery.shouldBlur(hoveredImage)}
                  <span class="text-xs font-semibold text-neutral-400">NSFW</span>
                {:else if hoveredThumbSrc}
                  <img
                    src={hoveredThumbSrc}
                    alt={hoveredImage?.filename ?? hoveredPoint.path}
                    class="w-full h-full object-contain"
                  />
                {:else}
                  <span class="text-xs text-neutral-500">{locale.t("common.loading")}</span>
                {/if}
              </div>

              {#if hoveredCluster}
                <div class="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-full bg-neutral-800 text-[11px] text-neutral-200 max-w-full">
                  <span
                    class="w-2 h-2 rounded-full shrink-0"
                    style="background-color: {hoveredCluster.color};"
                  ></span>
                  <span class="truncate">{hoveredCluster.label}</span>
                </div>
              {/if}

              <div class="text-[11px] font-medium text-neutral-200 truncate">
                {hoveredImage?.filename ?? hoveredPoint.path}
              </div>

              {#if promptSnippet(hoveredImage)}
                <p class="text-[11px] text-neutral-400 leading-snug line-clamp-3">
                  {promptSnippet(hoveredImage)}
                </p>
              {/if}

              <p class="text-[10px] text-neutral-500">
                {locale.t("gallery.map.click_hint")}
              </p>
            </div>
          {/if}
        {/if}
      </div>
    </div>
  </div>
{/if}
