<script lang="ts">
  import { onMount } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { generation } from "../../stores/generation.svelte.js";
  import { models } from "../../stores/models.svelte.js";
  import { connection } from "../../stores/connection.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import {
    downloadModel,
    uploadImage,
    uploadImageBytes,
    readClipboardImageSafe,
    checkNodeAvailable,
    isCustomNodeInstalled,
    installCustomNode,
    stopComfyui,
    startComfyui,
    generateControlnetPreprocessorPreview,
    saveToGalleryBytes,
  } from "../../utils/api.js";
  import {
    CONTROLNET_PRESETS,
    getPreset,
    getPresetDefaults,
    getPresetModel,
    getPresetPreprocessor,
    modelCategory,
    type ControlNetModelEntry,
  } from "../../config/controlnet-presets.js";
  import {
    CONTROLNET_INTENTS,
    CONTROLNET_PREPROCESSOR_OPTIONS,
    resolveControlNetIntent,
    type ControlNetIntent,
  } from "../../utils/controlnetIntents.js";
  import {
    buildDepthMapFilename,
    imageBytesFromPreprocessorEvent,
    isControlNetMapBypassed,
    resolveControlNetPrepareSource,
  } from "../../utils/controlnetPreview.js";
  import { MAX_CONTROLNET_SLOTS, type ControlNetSlot } from "../../utils/controlnetSlots.js";
  import { loadOutputImageForGenerationInput } from "../../utils/galleryActions.js";
  import { gallery } from "../../stores/gallery.svelte.js";
  import { imageEditor } from "../../stores/imageEditor.svelte.js";
  import { ipcListen, isTauri } from "../../utils/ipc.js";
  import { scrollCapture } from "../../utils/scrollCapture.js";
  import type { OutputImage } from "../../types/index.js";
  import GalleryPickerModal from "../gallery/GalleryPickerModal.svelte";
  import InfoTip from "../ui/InfoTip.svelte";
  import Spinner from "../ui/Spinner.svelte";

  interface PreprocessorPreviewState {
    promptId: string | null;
    status: "idle" | "preparing" | "ready" | "failed";
    url: string | null;
    mapBlob: Blob | null;
    sourceImage: string | null;
    sourceBlob: Blob | null;
    preprocessor: string | null;
    edited: boolean;
  }

  function emptyPreviewState(): PreprocessorPreviewState {
    return {
      promptId: null,
      status: "idle",
      url: null,
      mapBlob: null,
      sourceImage: null,
      sourceBlob: null,
      preprocessor: null,
      edited: false,
    };
  }

  let preprocessorAvailable = $state<boolean | null>(null);
  let animaLlliteAvailable = $state<boolean | null>(null);
  let installing = $state<"controlnet_aux" | false>(false);
  let installErrorFor = $state<{ controlnet_aux?: string | null }>({});
  let installStep = $state("");
  let installMessage = $state("");

  let downloading = $state<string | null>(null);
  let downloadingSlotId = $state<string | null>(null);
  let downloadError = $state<string | null>(null);
  let dlBytes = $state(0);
  let dlTotal = $state(0);

  let uploadingSlotId = $state<string | null>(null);
  let activePasteSlotId = $state<string | null>(null);
  let galleryPickerSlotId = $state<string | null>(null);

  let selectedIntentBySlot = $state<Record<string, ControlNetIntent | null>>({});
  let customPreprocessorBySlot = $state<Record<string, boolean>>({});
  let previewBySlot = $state<Record<string, PreprocessorPreviewState>>({});
  const expandedSlots = new SvelteSet<string>(
    generation.controlnetSlots[0]?.id ? [generation.controlnetSlots[0].id] : [],
  );

  const ANIMA_PRESET_IDS = ["depth", "anytest_2000", "anytest_1000", "inpainting"];

  const dlPercent = $derived(dlTotal > 0 ? Math.round((dlBytes / dlTotal) * 100) : 0);
  const controlnetStrengthMax = $derived(generation.isAnima ? 4 : 2);
  const enabledCount = $derived(generation.controlnetSlots.filter((s) => s.enabled).length);
  const canAddSlot = $derived(generation.controlnetSlots.length < MAX_CONTROLNET_SLOTS);
  const visibleControlNetPresets = $derived(
    generation.isAnima
      ? CONTROLNET_PRESETS
          .filter((preset) => ANIMA_PRESET_IDS.includes(preset.id))
          .sort((a, b) => ANIMA_PRESET_IDS.indexOf(a.id) - ANIMA_PRESET_IDS.indexOf(b.id))
      : CONTROLNET_PRESETS,
  );
  const customModeModels = $derived(
    generation.isAnima ? models.modelPatches : models.controlnetModels,
  );

  const pendingPreprocessorEvents = new Map<string, any>();
  const preprocessorTimeouts = new Map<string, ReturnType<typeof setTimeout>>();

  function slotIndexOf(slotId: string): number {
    return generation.controlnetSlots.findIndex((s) => s.id === slotId);
  }

  function clearPreprocessorPreviewTimeout(slotId: string) {
    const timer = preprocessorTimeouts.get(slotId);
    if (timer) {
      clearTimeout(timer);
      preprocessorTimeouts.delete(slotId);
    }
  }

  function resetPreprocessorPreview(slotId: string) {
    clearPreprocessorPreviewTimeout(slotId);
    const cur = previewBySlot[slotId];
    if (cur?.url?.startsWith("blob:")) URL.revokeObjectURL(cur.url);
    previewBySlot = {
      ...previewBySlot,
      [slotId]: emptyPreviewState(),
    };
  }

  function tauriDropZone(node: HTMLElement, slotId: string) {
    let currentSlotId = slotId;
    const handler = (e: Event) => {
      void handleTauriFileDrop(e, currentSlotId);
    };
    node.addEventListener("tauri-file-drop", handler);
    return {
      update(nextSlotId: string) {
        currentSlotId = nextSlotId;
      },
      destroy() {
        node.removeEventListener("tauri-file-drop", handler);
      },
    };
  }

  $effect(() => {
    const handler = (event: Event) => {
      const detail = (
        event as CustomEvent<{
          slotId: string;
          uploadedName: string;
          mapBlob: Blob;
          edited?: boolean;
        }>
      ).detail;
      if (!detail?.slotId || !detail.mapBlob) return;
      const cur = previewBySlot[detail.slotId];
      if (cur?.url?.startsWith("blob:")) URL.revokeObjectURL(cur.url);
      previewBySlot = {
        ...previewBySlot,
        [detail.slotId]: {
          promptId: null,
          status: "ready",
          url: URL.createObjectURL(detail.mapBlob),
          mapBlob: detail.mapBlob,
          sourceImage: cur?.sourceImage ?? null,
          sourceBlob: cur?.sourceBlob ?? null,
          preprocessor: cur?.preprocessor ?? null,
          edited: Boolean(detail.edited),
        },
      };
    };
    window.addEventListener("mooshie:controlnet-slot-updated", handler);
    return () => window.removeEventListener("mooshie:controlnet-slot-updated", handler);
  });

  $effect(() => {
    const handler = async (event: ClipboardEvent) => {
      if (!activePasteSlotId) return;
      const idx = slotIndexOf(activePasteSlotId);
      const slot = idx >= 0 ? generation.controlnetSlots[idx] : null;
      if (!slot || slot.image) return;
      const target = event.target as HTMLElement;
      if (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.isContentEditable) {
        return;
      }
      event.preventDefault();
      event.stopImmediatePropagation();
      await handleImagePaste(slot.id);
    };
    window.addEventListener("paste", handler, { capture: true });
    return () => window.removeEventListener("paste", handler, { capture: true });
  });

  async function nodePackageAvailable(packageName: string, verifyNode: string): Promise<boolean> {
    try {
      const installed = await isCustomNodeInstalled(packageName);
      if (installed) return true;
      return await checkNodeAvailable(verifyNode);
    } catch {
      return false;
    }
  }

  onMount(async () => {
    await ipcListen("download:progress", (event: any) => {
      const data = event.payload as {
        filename: string;
        downloaded: number;
        total: number;
        done: boolean;
      };
      if (data.done) {
        dlBytes = 0;
        dlTotal = 0;
      } else {
        dlBytes = data.downloaded;
        dlTotal = data.total;
      }
    });
    await ipcListen("install:progress", (event: any) => {
      const data = event.payload as {
        node_name: string;
        step: string;
        message: string;
        done: boolean;
      };
      installStep = data.step;
      installMessage = data.message;
    });
    try {
      [preprocessorAvailable, animaLlliteAvailable] = await Promise.all([
        nodePackageAvailable("comfyui_controlnet_aux", "CannyEdgePreprocessor"),
        checkNodeAvailable("AnimaLLLiteApply", ["model_patch"]).catch(() => false),
      ]);
    } catch {
      preprocessorAvailable = false;
      animaLlliteAvailable = false;
    }
    await ipcListen("comfyui:controlnet_preprocessor", handlePreprocessorPreviewEvent);
  });

  function isModelInstalled(entry: ControlNetModelEntry): boolean {
    const list =
      modelCategory(entry) === "model_patches" ? models.modelPatches : models.controlnetModels;
    return list.some((m) => m.endsWith(entry.filename));
  }

  function activePreprocessorFor(slot: ControlNetSlot): string | null {
    if (slot.mode === "preset" && slot.preset) {
      return getPresetPreprocessor(slot.preset, generation.modelFamily);
    }
    return slot.preprocessor && slot.preprocessor !== "none" ? slot.preprocessor : null;
  }

  function toggleExpand(slotId: string) {
    if (expandedSlots.has(slotId)) {
      expandedSlots.delete(slotId);
    } else {
      expandedSlots.add(slotId);
    }
  }

  function handleAddSlot() {
    const added = generation.addControlNetSlot();
    if (!added) return;
    expandedSlots.add(added.id);
    generation.saveSettings();
  }

  function handleRemoveSlot(slot: ControlNetSlot, index: number) {
    resetPreprocessorPreview(slot.id);
    expandedSlots.delete(slot.id);
    if (activePasteSlotId === slot.id) activePasteSlotId = null;
    generation.removeControlNetSlot(index);
    if (generation.controlnetSlots[0]) {
      expandedSlots.add(generation.controlnetSlots[0].id);
    }
    generation.saveSettings();
  }

  function toggleSlotEnabled(slot: ControlNetSlot) {
    slot.enabled = !slot.enabled;
    if (slot.enabled) {
      expandedSlots.add(slot.id);
    }
    generation.saveSettings();
  }

  function toggleMasterControlNet() {
    const next = !generation.controlnetEnabled;
    generation.controlnetEnabled = next;
    if (next && generation.controlnetSlots[0]) {
      expandedSlots.add(generation.controlnetSlots[0].id);
    }
    generation.saveSettings();
  }

  function slotSummary(slot: ControlNetSlot): string {
    const modelName = slot.model ? slot.model.split(/[\\/]/).pop() ?? slot.model : null;
    const presetLabel =
      slot.preset && getPreset(slot.preset)
        ? locale.t(`generation.controlnet.preset_${slot.preset}`)
        : null;
    const head = modelName ?? presetLabel;
    const pct = `${locale.formatDecimal(slot.strength, 2)}`;
    return head ? `${head} · ${pct}` : locale.t("generation.controlnet.unconfigured");
  }

  function applyPresetState(slot: ControlNetSlot, presetId: string) {
    slot.preset = presetId;
    slot.preprocessor = getPresetPreprocessor(presetId, generation.modelFamily);

    const defaults = getPresetDefaults(presetId, generation.modelFamily);
    if (defaults?.strength !== undefined) slot.strength = defaults.strength;
    if (defaults?.startPercent !== undefined) slot.startPercent = defaults.startPercent;
    if (defaults?.endPercent !== undefined) slot.endPercent = defaults.endPercent;

    const model = getPresetModel(presetId, generation.modelFamily);
    slot.model = model?.filename ?? null;
    return model;
  }

  async function selectPreset(slot: ControlNetSlot, presetId: string) {
    selectedIntentBySlot = { ...selectedIntentBySlot, [slot.id]: null };
    const preset = getPreset(presetId);
    if (!preset) return;

    if (slot.preset !== presetId) {
      const prev = previewBySlot[slot.id];
      if (prev?.sourceImage) {
        const idx = slotIndexOf(slot.id);
        if (idx >= 0) {
          generation.setControlNetSlotImage(
            idx,
            prev.sourceImage,
            prev.sourceBlob ? URL.createObjectURL(prev.sourceBlob) : null,
          );
        }
      }
      resetPreprocessorPreview(slot.id);
    }

    const model = applyPresetState(slot, presetId);
    if (model && !isModelInstalled(model)) {
      downloading = model.filename;
      downloadingSlotId = slot.id;
      downloadError = null;
      try {
        await downloadModel(model.url, modelCategory(model), model.filename);
        await models.refresh();
      } catch (e) {
        downloadError = locale.t("generation.controlnet.download_failed", { error: String(e) });
        slot.model = null;
      } finally {
        downloading = null;
        downloadingSlotId = null;
      }
    }
    generation.saveSettings();
  }

  function selectIntent(slot: ControlNetSlot, intent: ControlNetIntent) {
    selectedIntentBySlot = { ...selectedIntentBySlot, [slot.id]: intent };
    customPreprocessorBySlot = { ...customPreprocessorBySlot, [slot.id]: false };
    downloadError = null;
    const prev = previewBySlot[slot.id];
    if (prev?.sourceImage) {
      const idx = slotIndexOf(slot.id);
      if (idx >= 0) {
        generation.setControlNetSlotImage(
          idx,
          prev.sourceImage,
          prev.sourceBlob ? URL.createObjectURL(prev.sourceBlob) : null,
        );
      }
    }
    resetPreprocessorPreview(slot.id);

    const resolution = resolveControlNetIntent(
      intent,
      generation.modelFamily,
      models.controlnetModels,
      models.modelPatches,
    );
    const def = CONTROLNET_INTENTS.find((d) => d.id === intent);
    const presetModel = def?.presetId ? getPresetModel(def.presetId, generation.modelFamily) : null;
    const matchesPresetModel = !!(presetModel && resolution.matchedModel === presetModel.filename);
    slot.mode = def?.presetId && matchesPresetModel ? "preset" : "custom";
    slot.preset = def?.presetId ?? null;
    slot.preprocessor = resolution.preprocessor === "none" ? null : resolution.preprocessor;
    slot.model = resolution.matchedModel;
    generation.saveSettings();
  }

  async function downloadIntentSuggestedModel(slot: ControlNetSlot, model: ControlNetModelEntry) {
    downloading = model.filename;
    downloadingSlotId = slot.id;
    downloadError = null;
    try {
      await downloadModel(model.url, modelCategory(model), model.filename);
      await models.refresh();
      slot.model = model.filename;
      generation.saveSettings();
    } catch (e) {
      downloadError = locale.t("generation.controlnet.download_failed", { error: String(e) });
    } finally {
      downloading = null;
      downloadingSlotId = null;
    }
  }

  function clearPreview(slotId: string) {
    const idx = slotIndexOf(slotId);
    if (idx < 0) return;
    generation.setControlNetSlotImage(idx, null, null);
    resetPreprocessorPreview(slotId);
  }

  async function handleImageUpload(event: Event, slotId: string) {
    const input = event.target as HTMLInputElement;
    const file = input.files?.[0];
    input.value = "";
    const idx = slotIndexOf(slotId);
    if (!file || idx < 0) return;

    uploadingSlotId = slotId;
    try {
      const buffer = await file.arrayBuffer();
      const bytes = Array.from(new Uint8Array(buffer));
      const result = await uploadImageBytes(bytes, file.name);
      generation.setControlNetSlotImage(idx, result.name, URL.createObjectURL(file));
      resetPreprocessorPreview(slotId);
    } catch (e) {
      console.error("Failed to upload control image:", e);
    } finally {
      uploadingSlotId = null;
    }
  }

  async function handleImagePaste(slotId: string) {
    const idx = slotIndexOf(slotId);
    if (idx < 0) return;
    try {
      const bytes = await readClipboardImageSafe();
      uploadingSlotId = slotId;
      const result = await uploadImageBytes(bytes, "pasted_image.png");
      const blob = new Blob([new Uint8Array(bytes)], { type: "image/png" });
      const url = URL.createObjectURL(blob);
      generation.setControlNetSlotImage(idx, result.name, url);
      resetPreprocessorPreview(slotId);
    } catch (e) {
      console.error("Failed to paste image:", e);
    } finally {
      uploadingSlotId = null;
    }
  }

  async function handleImageDrop(event: DragEvent, slotId: string) {
    event.preventDefault();
    const file = event.dataTransfer?.files?.[0];
    const idx = slotIndexOf(slotId);
    if (!file || idx < 0) return;

    uploadingSlotId = slotId;
    try {
      const buffer = await file.arrayBuffer();
      const bytes = Array.from(new Uint8Array(buffer));
      const result = await uploadImageBytes(bytes, file.name);
      generation.setControlNetSlotImage(idx, result.name, URL.createObjectURL(file));
      resetPreprocessorPreview(slotId);
    } catch (e) {
      console.error("Failed to upload control image:", e);
    } finally {
      uploadingSlotId = null;
    }
  }

  async function handleTauriFileDrop(e: Event, slotId: string) {
    const idx = slotIndexOf(slotId);
    if (idx < 0) return;
    const { path } = (e as CustomEvent).detail as { path: string; filename: string };
    uploadingSlotId = slotId;
    try {
      const result = await uploadImage(path);
      if (isTauri) {
        const { readFile } = await import("@tauri-apps/plugin-fs");
        const bytes = await readFile(path);
        const blob = new Blob([bytes], { type: "image/png" });
        generation.setControlNetSlotImage(idx, result.name, URL.createObjectURL(blob));
      } else {
        generation.setControlNetSlotImage(idx, result.name, null);
      }
      resetPreprocessorPreview(slotId);
    } catch (e) {
      console.error("Failed to upload control image from Tauri drop:", e);
    } finally {
      uploadingSlotId = null;
    }
  }

  async function handleGalleryPicked(images: OutputImage[]) {
    const slotId = galleryPickerSlotId;
    galleryPickerSlotId = null;
    const image = images[0];
    if (!slotId || !image) return;
    const idx = slotIndexOf(slotId);
    if (idx < 0) return;

    uploadingSlotId = slotId;
    try {
      const { bytes, filename } = await loadOutputImageForGenerationInput(
        image,
        "controlnet_input.png",
      );
      const uploaded = await uploadImageBytes(bytes, filename, false);
      const url = URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type: "image/png" }));
      generation.setControlNetSlotImage(idx, uploaded.name, url);
      generation.controlnetSlots[idx].enabled = true;
      resetPreprocessorPreview(slotId);
      generation.saveSettings();
    } catch (e) {
      console.error("Failed to pick gallery image for ControlNet:", e);
    } finally {
      uploadingSlotId = null;
    }
  }

  async function installNodePackage(
    packageId: "controlnet_aux",
    repoUrl: string,
    folderName: string,
    verifyNode: string,
    onAvailableChange: (available: boolean) => void,
  ) {
    installing = packageId;
    installErrorFor = { ...installErrorFor, [packageId]: null };
    installStep = "clone";
    installMessage = locale.t("generation.controlnet.install_starting");
    try {
      await installCustomNode(repoUrl, folderName);

      installStep = "restart";
      installMessage = locale.t("generation.controlnet.install_stopping");
      connection.connected = false;
      await stopComfyui();

      installMessage = locale.t("generation.controlnet.install_starting_nodes");
      await startComfyui();

      installMessage = locale.t("generation.controlnet.install_waiting_ready");
      await new Promise<void>((resolve, reject) => {
        const timeout = setTimeout(() => {
          reject(new Error(locale.t("generation.controlnet.install_timeout")));
        }, 120_000);

        const unlistenReady = ipcListen("comfyui:server_ready", () => {
          clearTimeout(timeout);
          unlistenReady.then((fn) => fn());
          unlistenError.then((fn) => fn());
          resolve();
        });

        const unlistenError = ipcListen("comfyui:server_error", (event: any) => {
          clearTimeout(timeout);
          unlistenReady.then((fn) => fn());
          unlistenError.then((fn) => fn());
          reject(
            new Error(event.payload?.error || locale.t("generation.controlnet.install_start_failed")),
          );
        });
      });

      installStep = "verify";
      installMessage = locale.t("generation.controlnet.install_verifying");
      try {
        onAvailableChange(await checkNodeAvailable(verifyNode));
      } catch {
        onAvailableChange(false);
      }
      installing = false;
    } catch (e) {
      installErrorFor = {
        ...installErrorFor,
        [packageId]: locale.t("generation.controlnet.install_failed", { error: String(e) }),
      };
      installing = false;
    }
  }

  async function installPreprocessors() {
    await installNodePackage(
      "controlnet_aux",
      "https://github.com/Fannovel16/comfyui_controlnet_aux",
      "comfyui_controlnet_aux",
      "CannyEdgePreprocessor",
      (avail) => {
        preprocessorAvailable = avail;
      },
    );
  }

  async function applyPreparedPreprocessorImage(slotId: string, data: any) {
    clearPreprocessorPreviewTimeout(slotId);
    const idx = slotIndexOf(slotId);
    const prev = previewBySlot[slotId] ?? emptyPreviewState();
    try {
      const result = await imageBytesFromPreprocessorEvent(data);
      if (!result) throw new Error(locale.t("generation.controlnet.no_image_data"));
      const origImage = prev.sourceImage ?? (idx >= 0 ? generation.controlnetSlots[idx].image : null);
      let origBlob = prev.sourceBlob;
      if (!origBlob && idx >= 0 && generation.controlnetSlots[idx].imagePreviewUrl) {
        try {
          const resp = await fetch(generation.controlnetSlots[idx].imagePreviewUrl!);
          if (resp.ok) origBlob = await resp.blob();
        } catch {
          // Non-fatal if source preview blob cannot be captured
        }
      }
      const usedPreprocessor =
        prev.preprocessor ??
        (idx >= 0 ? activePreprocessorFor(generation.controlnetSlots[idx]) : null);

      if (idx >= 0) {
        const filename = `controlnet-preprocessed-${Date.now()}.png`;
        const uploaded = await uploadImageBytes(result.bytes, filename);
        generation.controlnetSlots[idx].preprocessor = null;
        generation.setControlNetSlotImage(idx, uploaded.name, URL.createObjectURL(result.blob));
        generation.saveSettings();
      }
      if (prev.url?.startsWith("blob:")) URL.revokeObjectURL(prev.url);
      previewBySlot = {
        ...previewBySlot,
        [slotId]: {
          promptId: null,
          status: "ready",
          url: URL.createObjectURL(result.blob),
          mapBlob: result.blob,
          sourceImage: origImage,
          sourceBlob: origBlob,
          preprocessor: usedPreprocessor,
          edited: false,
        },
      };
    } catch {
      previewBySlot = {
        ...previewBySlot,
        [slotId]: { ...prev, promptId: null, status: "failed" },
      };
    }
  }

  async function handlePreprocessorPreviewEvent(event: any) {
    const data = event.payload;
    const pid = data?.prompt_id;
    if (!pid) return;
    const match = Object.entries(previewBySlot).find(([, st]) => st.promptId === pid);
    if (match) {
      await applyPreparedPreprocessorImage(match[0], data);
      return;
    }
    pendingPreprocessorEvents.set(pid, data);
  }

  async function preparePreprocessorImage(slot: ControlNetSlot) {
    const prev = previewBySlot[slot.id] ?? emptyPreviewState();
    const presetPreprocessor =
      slot.mode === "preset" && slot.preset
        ? getPresetPreprocessor(slot.preset, generation.modelFamily)
        : null;
    const { inputImage, preprocessor } = resolveControlNetPrepareSource(
      slot.image,
      slot.preprocessor,
      presetPreprocessor,
      { sourceImage: prev.sourceImage, preprocessor: prev.preprocessor },
    );
    if (!inputImage || !preprocessor) return;

    const origImage = prev.sourceImage ?? slot.image;
    let origBlob = prev.sourceBlob;
    if (!origBlob && slot.imagePreviewUrl) {
      try {
        const resp = await fetch(slot.imagePreviewUrl);
        if (resp.ok) origBlob = await resp.blob();
      } catch {
        // Non-fatal
      }
    }

    if (prev.url?.startsWith("blob:")) URL.revokeObjectURL(prev.url);
    previewBySlot = {
      ...previewBySlot,
      [slot.id]: {
        promptId: null,
        status: "preparing",
        url: null,
        mapBlob: null,
        sourceImage: origImage,
        sourceBlob: origBlob,
        preprocessor,
        edited: false,
      },
    };
    clearPreprocessorPreviewTimeout(slot.id);

    const timer = setTimeout(() => {
      const cur = previewBySlot[slot.id];
      if (cur?.status === "preparing") {
        previewBySlot = {
          ...previewBySlot,
          [slot.id]: { ...cur, promptId: null, status: "failed" },
        };
      }
      preprocessorTimeouts.delete(slot.id);
    }, 120_000);
    preprocessorTimeouts.set(slot.id, timer);

    try {
      const result = await generateControlnetPreprocessorPreview(inputImage, preprocessor);
      const buffered = pendingPreprocessorEvents.get(result.prompt_id);
      if (buffered) {
        pendingPreprocessorEvents.delete(result.prompt_id);
        previewBySlot = {
          ...previewBySlot,
          [slot.id]: { ...previewBySlot[slot.id], promptId: result.prompt_id },
        };
        await applyPreparedPreprocessorImage(slot.id, buffered);
      } else {
        previewBySlot = {
          ...previewBySlot,
          [slot.id]: { ...previewBySlot[slot.id], promptId: result.prompt_id },
        };
      }
    } catch {
      clearPreprocessorPreviewTimeout(slot.id);
      const cur = previewBySlot[slot.id] ?? emptyPreviewState();
      previewBySlot = {
        ...previewBySlot,
        [slot.id]: { ...cur, promptId: null, status: "failed" },
      };
    }
  }

  async function openSlotMapInEditor(slot: ControlNetSlot, fromPreview: boolean) {
    const prev = previewBySlot[slot.id];
    const label = slot.preset ?? prev?.preprocessor ?? slot.preprocessor ?? undefined;
    if (fromPreview && prev?.mapBlob) {
      imageEditor.openControlNetMap({
        blob: prev.mapBlob,
        name: buildDepthMapFilename(prev.sourceImage ?? slot.image),
        guideBlob: prev.sourceBlob,
        slotId: slot.id,
        label,
      });
      return;
    }
    if (!slot.imagePreviewUrl) return;
    let mapBlob: Blob | null = null;
    try {
      const resp = await fetch(slot.imagePreviewUrl);
      if (resp.ok) mapBlob = await resp.blob();
    } catch {
      // Fall back to direct URL if fetch fails
    }
    imageEditor.openControlNetMap({
      blob: mapBlob,
      url: mapBlob ? null : slot.imagePreviewUrl,
      name: slot.image || "controlnet_map.png",
      guideBlob: prev?.sourceBlob ?? null,
      slotId: slot.id,
      label,
    });
  }

  async function savePreviewMapToGallery(slot: ControlNetSlot) {
    const prev = previewBySlot[slot.id];
    if (!prev?.mapBlob) return;
    try {
      const bytes = Array.from(new Uint8Array(await prev.mapBlob.arrayBuffer()));
      const filename = buildDepthMapFilename(prev.sourceImage ?? slot.image);
      const saved = await saveToGalleryBytes(
        bytes,
        filename,
        `controlmap_${Date.now()}`,
        undefined,
        prev.preprocessor ? { depth_preprocessor: prev.preprocessor } : undefined,
        generation.metadataMode,
        false,
      );
      await gallery.addPersistedImage(saved, undefined, false);
      gallery.showToast(locale.t("generation.controlnet.map_saved"), "success");
    } catch (e) {
      console.error("Failed to save ControlNet map:", e);
      gallery.showToast(locale.t("gallery.toast.failed_load"), "error");
    }
  }

  function revertToOriginalImage(slot: ControlNetSlot) {
    const prev = previewBySlot[slot.id];
    if (!prev?.sourceImage) return;
    const idx = slotIndexOf(slot.id);
    if (idx < 0) return;
    if (prev.preprocessor) {
      generation.controlnetSlots[idx].preprocessor = prev.preprocessor;
    } else if (slot.mode === "preset" && slot.preset) {
      generation.controlnetSlots[idx].preprocessor = getPresetPreprocessor(
        slot.preset,
        generation.modelFamily,
      );
    }
    generation.setControlNetSlotImage(
      idx,
      prev.sourceImage,
      prev.sourceBlob ? URL.createObjectURL(prev.sourceBlob) : null,
    );
    resetPreprocessorPreview(slot.id);
    generation.saveSettings();
  }

  function presetAvailable(presetId: string): boolean {
    const preset = getPreset(presetId);
    if (!preset) return false;
    if (preset.requiresMode === "inpainting" && generation.mode !== "inpainting") return false;
    return getPresetModel(presetId, generation.modelFamily) !== null;
  }

  function presetUnavailableText(presetId: string): string {
    const preset = getPreset(presetId);
    if (preset?.requiresMode === "inpainting" && generation.mode !== "inpainting") {
      return locale.t("generation.controlnet.requires_inpainting");
    }
    return locale.t("generation.controlnet.not_available");
  }
</script>

<div class="space-y-3">
  <!-- Header row: title + add layer + master switch -->
  <div class="flex items-center justify-between gap-2 pb-2 border-b border-neutral-800/80">
    <div class="flex items-center gap-1.5 min-w-0">
      <span class="text-xs font-medium text-neutral-300">
        {locale.t("generation.controlnet.title")}
      </span>
      <InfoTip text={locale.t("generation.controlnet.tip")} />
      {#if generation.controlnetSlots.length > 1}
        <span class="text-[11px] text-neutral-500 tabular-nums">
          ({enabledCount}/{generation.controlnetSlots.length})
        </span>
      {/if}
    </div>
    <div class="flex items-center gap-2 shrink-0">
      {#if canAddSlot}
        <button
          type="button"
          onclick={handleAddSlot}
          class="px-2 py-1 rounded text-[11px] font-medium border border-neutral-700 text-neutral-300 hover:border-indigo-500 hover:text-indigo-200 transition-colors"
        >
          + {locale.t("generation.controlnet.add_layer")}
        </button>
      {/if}
      <button
        type="button"
        onclick={toggleMasterControlNet}
        aria-pressed={generation.controlnetEnabled}
        title={locale.t("generation.controlnet.toggle")}
        class="relative w-10 h-5 rounded-full transition-colors {generation.controlnetEnabled
          ? 'bg-indigo-600'
          : 'bg-neutral-700'}"
      >
        <span
          class="absolute top-0.5 left-0.5 w-4 h-4 rounded-full bg-white transition-transform {generation.controlnetEnabled
            ? 'translate-x-5'
            : ''}"
        ></span>
      </button>
    </div>
  </div>

  {#if generation.isAnima && animaLlliteAvailable === false}
    <div class="rounded-lg border border-amber-500/30 bg-amber-950/20 px-2.5 py-2 text-xs text-amber-200">
      {locale.t("generation.controlnet.anima_lllite_unsupported")}
    </div>
  {/if}

  {#if preprocessorAvailable === false}
    <div class="rounded-lg border border-amber-500/30 bg-amber-950/20 px-2.5 py-2 space-y-2">
      {#if installing === "controlnet_aux"}
        <div class="flex items-center gap-2 text-xs text-amber-200">
          <Spinner size="h-3.5 w-3.5" />
          <span>
            {installStep === "clone"
              ? locale.t("generation.controlnet.clone_step")
              : installStep === "pip"
                ? locale.t("generation.controlnet.pip_step")
                : installStep === "restart"
                  ? locale.t("generation.controlnet.restart_step")
                  : installStep === "verify"
                    ? locale.t("generation.controlnet.verify_step")
                    : locale.t("generation.controlnet.installing_step")}
          </span>
        </div>
        {#if installMessage}
          <div class="rounded bg-neutral-900/70 px-2 py-1 font-mono text-[10px] text-neutral-400 max-h-20 overflow-y-auto break-all">
            {installMessage}
          </div>
        {/if}
      {:else}
        <button
          type="button"
          onclick={installPreprocessors}
          disabled={installing !== false}
          class="w-full py-1.5 rounded bg-amber-600/90 hover:bg-amber-500 disabled:opacity-50 text-xs font-medium text-white transition-colors"
        >
          {locale.t("generation.controlnet.preprocessor_install")}
        </button>
        {#if installErrorFor.controlnet_aux}
          <div class="text-xs text-red-400">{installErrorFor.controlnet_aux}</div>
        {/if}
      {/if}
    </div>
  {/if}

  <!-- ControlNet Stack (up to MAX_CONTROLNET_SLOTS hairline rows) -->
  <ul class="divide-y divide-neutral-800/80">
    {#each generation.controlnetSlots as slot, index (slot.id)}
      {@const isExpanded = expandedSlots.has(slot.id)}
      {@const activeIntent = selectedIntentBySlot[slot.id] ?? null}
      {@const activePreprocessor = activePreprocessorFor(slot)}
      {@const preview = previewBySlot[slot.id]}
      {@const customPrepFlag = customPreprocessorBySlot[slot.id] ?? false}
      {@const intentResolution = activeIntent
        ? resolveControlNetIntent(
            activeIntent,
            generation.modelFamily,
            models.controlnetModels,
            models.modelPatches,
          )
        : null}
      {@const intentPresetModel = activeIntent
        ? (() => {
            const def = CONTROLNET_INTENTS.find((d) => d.id === activeIntent);
            return def?.presetId ? getPresetModel(def.presetId, generation.modelFamily) : null;
          })()
        : null}
      <li class="py-2 first:pt-0 last:pb-0">
        <!-- Row Header -->
        <div
          role="button"
          tabindex="0"
          onclick={() => toggleExpand(slot.id)}
          onkeydown={(e) => {
            if (e.key === "Enter" || e.key === " ") {
              e.preventDefault();
              toggleExpand(slot.id);
            }
          }}
          class="flex items-center justify-between gap-2 py-1 rounded hover:bg-neutral-800/40 px-1 -mx-1 cursor-pointer transition-colors"
        >
          <div class="flex items-center gap-2 min-w-0">
            <svg
              class="w-3 h-3 text-neutral-500 shrink-0 transition-transform {isExpanded ? 'rotate-90' : ''}"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="2"
            >
              <path d="M9 18l6-6-6-6" />
            </svg>
            <span class="text-xs font-medium text-neutral-200 tabular-nums shrink-0">
              {locale.t("generation.controlnet.layer_label", { index: String(index + 1) })}
            </span>
            <span class="text-[11px] text-neutral-500 truncate tabular-nums">
              {slotSummary(slot)}
            </span>
          </div>
          <div class="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              onclick={(e) => {
                e.stopPropagation();
                toggleSlotEnabled(slot);
              }}
              aria-pressed={slot.enabled}
              aria-label={locale.t("generation.controlnet.toggle")}
              class="relative w-8 h-4 rounded-full transition-colors {slot.enabled
                ? 'bg-indigo-600'
                : 'bg-neutral-700'}"
            >
              <span
                class="absolute top-0.5 left-0.5 w-3 h-3 rounded-full bg-white transition-transform {slot.enabled
                  ? 'translate-x-4'
                  : ''}"
              ></span>
            </button>
            {#if generation.controlnetSlots.length > 1 || slot.image || slot.model}
              <button
                type="button"
                onclick={(e) => {
                  e.stopPropagation();
                  handleRemoveSlot(slot, index);
                }}
                title={locale.t("generation.controlnet.remove_layer")}
                aria-label={locale.t("generation.controlnet.remove_layer")}
                class="w-5 h-5 flex items-center justify-center rounded text-neutral-500 hover:text-red-300 hover:bg-neutral-800 transition-colors"
              >
                &times;
              </button>
            {/if}
          </div>
        </div>

        {#if isExpanded}
          <div class="pt-2.5 space-y-3">
            <!-- Quick Intent Picker -->
            <div class="space-y-1.5">
              <div class="flex items-center gap-1">
                <span class="text-xs text-neutral-400">
                  {locale.t("generation.controlnet.intent_label")}
                </span>
                <InfoTip text={locale.t("generation.controlnet.intent_tip")} />
              </div>
              <div class="flex flex-wrap gap-1.5">
                {#each CONTROLNET_INTENTS as item}
                  <button
                    type="button"
                    onclick={() => selectIntent(slot, item.id)}
                    class="px-2.5 py-1 rounded-full text-[11px] font-medium border transition-colors {activeIntent === item.id
                      ? 'bg-indigo-600 border-indigo-500 text-white'
                      : 'bg-neutral-800/80 border-neutral-700 text-neutral-300 hover:border-neutral-500'}"
                  >
                    {locale.t(item.labelKey)}
                  </button>
                {/each}
              </div>
              {#if intentResolution && !intentResolution.matchedModel}
                <div class="flex items-center justify-between gap-2 rounded-lg border border-amber-500/30 bg-amber-950/20 px-2.5 py-1.5 text-[11px] text-amber-200">
                  <span class="truncate">
                    {locale.t("generation.controlnet.intent_no_model")}: {intentResolution.suggestedModelHint}
                  </span>
                  {#if intentPresetModel && !isModelInstalled(intentPresetModel)}
                    <button
                      type="button"
                      disabled={downloading !== null}
                      onclick={() => downloadIntentSuggestedModel(slot, intentPresetModel)}
                      class="shrink-0 inline-flex items-center gap-1 px-2 py-0.5 rounded bg-amber-500/20 hover:bg-amber-500/30 text-amber-200 font-medium transition-colors disabled:opacity-50"
                    >
                      {#if downloading === intentPresetModel.filename}
                        <Spinner size="h-3 w-3" />
                      {/if}
                      {locale.t("generation.controlnet.download_suggested")}
                    </button>
                  {/if}
                </div>
              {/if}
            </div>

            <!-- Mode Tabs (Presets vs Custom) -->
            <div class="flex gap-1 bg-neutral-900/70 rounded-lg p-0.5 border border-neutral-800">
              <button
                type="button"
                onclick={() => {
                  slot.mode = "preset";
                  generation.saveSettings();
                }}
                class="flex-1 py-1 rounded text-xs font-medium transition-colors {slot.mode === 'preset'
                  ? 'bg-neutral-800 text-neutral-100'
                  : 'text-neutral-400 hover:text-neutral-200'}"
              >
                {locale.t("generation.controlnet.presets")}
              </button>
              <button
                type="button"
                onclick={() => {
                  slot.mode = "custom";
                  generation.saveSettings();
                }}
                class="flex-1 py-1 rounded text-xs font-medium transition-colors {slot.mode === 'custom'
                  ? 'bg-neutral-800 text-neutral-100'
                  : 'text-neutral-400 hover:text-neutral-200'}"
              >
                {locale.t("generation.controlnet.custom")}
              </button>
            </div>

            {#if slot.mode === "preset"}
              <div class="grid grid-cols-2 gap-1.5">
                {#each visibleControlNetPresets as preset}
                  {@const available = presetAvailable(preset.id)}
                  {@const isActive = slot.preset === preset.id}
                  <div
                    role="button"
                    tabindex={available && downloading === null ? 0 : -1}
                    aria-disabled={!available || downloading !== null}
                    onclick={() => {
                      if (available && downloading === null) void selectPreset(slot, preset.id);
                    }}
                    onkeydown={(e) => {
                      if ((e.key === "Enter" || e.key === " ") && available && downloading === null) {
                        e.preventDefault();
                        void selectPreset(slot, preset.id);
                      }
                    }}
                    class="flex items-center justify-between gap-1 px-2.5 py-2 rounded-lg border text-left transition-colors {isActive
                      ? 'bg-indigo-600/20 border-indigo-500 text-indigo-100 cursor-pointer'
                      : available
                        ? 'bg-neutral-800/60 border-neutral-700/80 text-neutral-200 hover:border-neutral-500 cursor-pointer'
                        : 'bg-neutral-900/40 border-neutral-800 text-neutral-500 opacity-55 cursor-not-allowed'}"
                  >
                    <span class="text-xs font-medium truncate">
                      {locale.t("generation.controlnet.preset_" + preset.id)}
                    </span>
                    <InfoTip
                      text={available
                        ? locale.t("generation.controlnet.preset_" + preset.id + "_desc")
                        : presetUnavailableText(preset.id)}
                    />
                  </div>
                {/each}
              </div>
            {:else}
              <!-- Custom Mode: Model & Preprocessor -->
              <div class="space-y-2">
                <div>
                  <label class="block text-xs text-neutral-400 mb-1">
                    {locale.t("generation.controlnet.controlnet_model")}<InfoTip
                      text={locale.t("generation.controlnet.model_tip")}
                    />
                  </label>
                  <select
                    bind:value={slot.model}
                    onchange={() => generation.saveSettings()}
                    class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2.5 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500"
                  >
                    <option value={null}>{locale.t("generation.controlnet.select_model")}</option>
                    {#each customModeModels as m}
                      <option value={m}>{m}</option>
                    {/each}
                  </select>
                </div>

                <div class="flex items-center gap-2">
                  <input
                    type="checkbox"
                    id={`cn-use-prep-${slot.id}`}
                    checked={!!slot.preprocessor && slot.preprocessor !== "none"}
                    onchange={(e) => {
                      slot.preprocessor = (e.target as HTMLInputElement).checked
                        ? "CannyEdgePreprocessor"
                        : null;
                      customPreprocessorBySlot = { ...customPreprocessorBySlot, [slot.id]: false };
                      generation.saveSettings();
                    }}
                    class="w-3.5 h-3.5 accent-indigo-500 rounded"
                  />
                  <label for={`cn-use-prep-${slot.id}`} class="text-xs text-neutral-400">
                    {locale.t("generation.controlnet.use_preprocessor")}
                  </label>
                </div>

                {#if slot.preprocessor && slot.preprocessor !== "none"}
                  {@const inKnownList = CONTROLNET_PREPROCESSOR_OPTIONS.includes(slot.preprocessor)}
                  <div class="space-y-1.5">
                    <label for={`cn-prep-select-${slot.id}`} class="block text-xs text-neutral-400">
                      {locale.t("generation.controlnet.preprocessor_label")}
                    </label>
                    <select
                      id={`cn-prep-select-${slot.id}`}
                      value={customPrepFlag
                        ? "__custom__"
                        : inKnownList
                          ? slot.preprocessor
                          : "__custom__"}
                      onchange={(e) => {
                        const val = (e.target as HTMLSelectElement).value;
                        if (val === "__custom__") {
                          customPreprocessorBySlot = {
                            ...customPreprocessorBySlot,
                            [slot.id]: true,
                          };
                        } else {
                          customPreprocessorBySlot = {
                            ...customPreprocessorBySlot,
                            [slot.id]: false,
                          };
                          slot.preprocessor = val || null;
                          generation.saveSettings();
                        }
                      }}
                      class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2.5 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500"
                    >
                      {#each CONTROLNET_PREPROCESSOR_OPTIONS as opt}
                        <option value={opt}>{opt}</option>
                      {/each}
                      {#if !inKnownList && slot.preprocessor}
                        <option value={slot.preprocessor}>{slot.preprocessor}</option>
                      {/if}
                      <option value="__custom__">
                        {locale.t("generation.controlnet.preprocessor_custom_option")}
                      </option>
                    </select>
                    {#if customPrepFlag || !inKnownList}
                      <input
                        type="text"
                        bind:value={slot.preprocessor}
                        onchange={() => generation.saveSettings()}
                        placeholder={locale.t("generation.controlnet.preprocessor_placeholder")}
                        class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2.5 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500"
                      />
                    {/if}
                  </div>
                {/if}
              </div>
            {/if}

            {#if downloading && downloadingSlotId === slot.id}
              <div class="rounded-lg bg-neutral-800/80 px-2.5 py-2 space-y-1">
                <div class="flex items-center justify-between text-[11px] text-neutral-400">
                  <span class="flex items-center gap-1.5 truncate mr-2">
                    <Spinner size="h-3 w-3" />
                    <span class="truncate">
                      {locale.t("generation.controlnet.downloading", { model: downloading || "" })}
                    </span>
                  </span>
                  {#if dlTotal > 0}
                    <span class="shrink-0 tabular-nums">
                      {locale.formatBytes(dlBytes)} / {locale.formatBytes(dlTotal)} ({dlPercent}%)
                    </span>
                  {/if}
                </div>
                {#if dlTotal > 0}
                  <div class="w-full bg-neutral-700 rounded-full h-1.5 overflow-hidden">
                    <div
                      class="bg-indigo-400 h-full rounded-full transition-[width] duration-300 ease-out"
                      style="width: {dlPercent}%"
                    ></div>
                  </div>
                {/if}
              </div>
            {/if}
            {#if downloadError && downloadingSlotId === slot.id}
              <div class="text-xs text-red-400">{downloadError}</div>
            {/if}

            <!-- Preprocessor Preview -->
            {#if (activePreprocessor || preview?.status === "ready" || preview?.status === "preparing" || preview?.status === "failed") && slot.image}
              {@const bypassed = isControlNetMapBypassed(slot.preprocessor, preview?.status, preview?.edited)}
              <div class="space-y-1.5">
                <div class="flex items-center justify-between gap-2">
                  <span class="text-xs text-neutral-400">
                    {locale.t("generation.controlnet.prepare_preprocessor")}<InfoTip
                      text={locale.t("generation.controlnet.prepare_preprocessor_tip")}
                    />
                  </span>
                  <div class="flex items-center gap-2">
                    {#if preview?.status === "preparing"}
                      <span class="inline-flex items-center gap-1.5 text-xs text-neutral-300">
                        <Spinner size="h-3 w-3" />
                        {locale.t("generation.controlnet.preprocessor_preparing")}
                      </span>
                    {:else if preview?.status === "ready"}
                      <span class="text-xs {preview.edited ? 'text-indigo-300' : 'text-green-400'}">
                        {preview.edited
                          ? locale.t("generation.controlnet.map_edited")
                          : bypassed
                            ? locale.t("generation.controlnet.preprocessor_ready")
                            : locale.t("generation.controlnet.preprocessor_ready")}
                      </span>
                      <button
                        type="button"
                        onclick={() => void preparePreprocessorImage(slot)}
                        class="text-xs text-indigo-400 hover:text-indigo-300"
                        title={locale.t("generation.controlnet.preprocessor_rerun")}
                      >
                        ↺
                      </button>
                    {:else if preview?.status === "failed"}
                      <span class="text-xs text-red-400">
                        {locale.t("generation.controlnet.preprocessor_preview_failed")}
                      </span>
                      <button
                        type="button"
                        onclick={() => void preparePreprocessorImage(slot)}
                        class="text-xs text-indigo-400 hover:text-indigo-300"
                        title={locale.t("generation.controlnet.preprocessor_retry")}
                      >
                        ↺
                      </button>
                    {:else}
                      <button
                        type="button"
                        onclick={() => void preparePreprocessorImage(slot)}
                        class="px-2 py-0.5 rounded bg-neutral-800 hover:bg-neutral-700 border border-neutral-700 text-xs text-neutral-200 transition-colors"
                      >
                        {locale.t("generation.controlnet.prepare_preprocessor")}
                      </button>
                    {/if}
                  </div>
                </div>
                {#if preview?.url}
                  <div class="rounded-lg border border-neutral-800 bg-neutral-950/60 p-1.5 space-y-1.5">
                    <img
                      src={preview.url}
                      alt={locale.t("controlnet.preprocessor_preview_alt")}
                      class="w-full max-h-32 object-contain rounded"
                    />
                    <div class="flex items-center gap-1.5">
                      <button
                        type="button"
                        onclick={() => void openSlotMapInEditor(slot, true)}
                        class="flex-1 py-1 rounded bg-neutral-800 hover:bg-neutral-700 text-[11px] text-neutral-200 transition-colors"
                      >
                        {locale.t("generation.controlnet.edit_map")}
                      </button>
                      <button
                        type="button"
                        onclick={() => void savePreviewMapToGallery(slot)}
                        class="px-2.5 py-1 rounded bg-neutral-800 hover:bg-neutral-700 text-[11px] text-neutral-200 transition-colors"
                      >
                        {locale.t("generation.controlnet.save_map")}
                      </button>
                      {#if preview.sourceImage}
                        <button
                          type="button"
                          onclick={() => revertToOriginalImage(slot)}
                          class="px-2.5 py-1 rounded bg-neutral-800 hover:bg-neutral-700 text-[11px] text-neutral-300 transition-colors"
                        >
                          {locale.t("generation.controlnet.use_original")}
                        </button>
                      {/if}
                    </div>
                  </div>
                {/if}
              </div>
            {/if}

            <!-- Control Image Drop / Browse / Paste / Gallery -->
            <div class="space-y-1.5">
              <div class="flex items-center justify-between">
                <span class="text-xs text-neutral-400">
                  {locale.t("generation.controlnet.control_image_label")}<InfoTip
                    text={locale.t("generation.controlnet.image_tip")}
                  />
                </span>
                {#if slot.image}
                  <button
                    type="button"
                    onclick={() => clearPreview(slot.id)}
                    class="text-[11px] text-neutral-400 hover:text-red-300 transition-colors"
                  >
                    {locale.t("generation.controlnet.remove")}
                  </button>
                {/if}
              </div>

              {#if slot.imagePreviewUrl || slot.image}
                <div class="rounded-lg border border-neutral-800 bg-neutral-950/60 p-1.5 space-y-1.5">
                  {#if slot.imagePreviewUrl}
                    <img
                      src={slot.imagePreviewUrl}
                      alt={locale.t("generation.controlnet.control_image_alt")}
                      class="w-full max-h-40 object-contain rounded"
                    />
                  {:else}
                    <div class="py-4 text-center text-xs text-neutral-400 truncate px-2">
                      {slot.image}
                    </div>
                  {/if}
                  <div class="flex items-center gap-1.5">
                    <label class="flex-1 text-center py-1 rounded bg-neutral-800 hover:bg-neutral-700 text-[11px] text-neutral-200 cursor-pointer transition-colors">
                      {locale.t("generation.controlnet.replace")}
                      <input
                        type="file"
                        accept="image/*"
                        class="hidden"
                        onchange={(e) => void handleImageUpload(e, slot.id)}
                      />
                    </label>
                    <button
                      type="button"
                      onclick={() => (galleryPickerSlotId = slot.id)}
                      class="px-2.5 py-1 rounded bg-neutral-800 hover:bg-neutral-700 text-[11px] text-neutral-200 transition-colors"
                    >
                      {locale.t("generation.controlnet.pick_gallery")}
                    </button>
                    {#if slot.imagePreviewUrl}
                      <button
                        type="button"
                        onclick={() => void openSlotMapInEditor(slot, false)}
                        class="px-2.5 py-1 rounded bg-neutral-800 hover:bg-neutral-700 text-[11px] text-neutral-200 transition-colors"
                      >
                        {locale.t("generation.controlnet.edit_image")}
                      </button>
                    {/if}
                  </div>
                </div>
              {:else}
                <div
                  use:tauriDropZone={slot.id}
                  role="region"
                  onfocusin={() => (activePasteSlotId = slot.id)}
                  onmouseenter={() => (activePasteSlotId = slot.id)}
                  onmouseleave={() => {
                    if (activePasteSlotId === slot.id) activePasteSlotId = null;
                  }}
                  ondragover={(e) => e.preventDefault()}
                  ondrop={(e) => void handleImageDrop(e, slot.id)}
                  class="rounded-lg border border-dashed border-neutral-700 hover:border-indigo-500/70 focus-within:border-indigo-500 bg-neutral-900/40 px-3 py-3 text-center space-y-2 transition-colors outline-none"
                >
                  {#if uploadingSlotId === slot.id}
                    <div class="flex items-center justify-center gap-1.5 text-xs text-neutral-400 py-1">
                      <Spinner size="h-3.5 w-3.5" />
                      <span>{locale.t("generation.controlnet.uploading")}</span>
                    </div>
                  {:else}
                    <div class="flex flex-wrap items-center justify-center gap-1.5">
                      <label class="px-2.5 py-1 rounded bg-neutral-800 hover:bg-neutral-700 text-xs text-neutral-200 cursor-pointer transition-colors">
                        {locale.t("generation.controlnet.browse_or_drop")}
                        <input
                          type="file"
                          accept="image/*"
                          class="hidden"
                          onchange={(e) => void handleImageUpload(e, slot.id)}
                        />
                      </label>
                      <button
                        type="button"
                        onclick={() => (galleryPickerSlotId = slot.id)}
                        class="px-2.5 py-1 rounded bg-neutral-800 hover:bg-neutral-700 text-xs text-neutral-200 transition-colors"
                      >
                        {locale.t("generation.controlnet.pick_gallery")}
                      </button>
                      <button
                        type="button"
                        onclick={() => void handleImagePaste(slot.id)}
                        class="px-2.5 py-1 rounded bg-neutral-800 hover:bg-neutral-700 text-xs text-neutral-200 transition-colors"
                      >
                        {locale.t("generation.controlnet.paste")}
                      </button>
                    </div>
                  {/if}
                </div>
              {/if}
            </div>

            <!-- Strength, Start %, End % Sliders -->
            <div use:scrollCapture>
              <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
                <span>
                  {locale.t("generation.controlnet.strength")}<InfoTip
                    text={locale.t("generation.controlnet.strength_tip")}
                  />
                </span>
                <span class="text-neutral-300 tabular-nums">
                  {locale.formatDecimal(slot.strength, 2)}
                </span>
              </label>
              <input
                type="range"
                bind:value={slot.strength}
                min="0"
                max={controlnetStrengthMax}
                step="0.05"
                onchange={() => generation.saveSettings()}
                class="w-full accent-indigo-500"
              />
            </div>

            <div class="grid grid-cols-2 gap-3">
              <div use:scrollCapture>
                <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
                  <span>
                    {locale.t("generation.controlnet.start_percent")}<InfoTip
                      text={locale.t("generation.controlnet.start_percent_tip")}
                    />
                  </span>
                  <span class="text-neutral-300 tabular-nums">
                    {locale.formatPercent(slot.startPercent * 100, 0)}
                  </span>
                </label>
                <input
                  type="range"
                  bind:value={slot.startPercent}
                  min="0"
                  max="1"
                  step="0.05"
                  onchange={() => generation.saveSettings()}
                  class="w-full accent-indigo-500"
                />
              </div>

              <div use:scrollCapture>
                <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
                  <span>
                    {locale.t("generation.controlnet.end_percent")}<InfoTip
                      text={locale.t("generation.controlnet.end_percent_tip")}
                    />
                  </span>
                  <span class="text-neutral-300 tabular-nums">
                    {locale.formatPercent(slot.endPercent * 100, 0)}
                  </span>
                </label>
                <input
                  type="range"
                  bind:value={slot.endPercent}
                  min="0"
                  max="1"
                  step="0.05"
                  onchange={() => generation.saveSettings()}
                  class="w-full accent-indigo-500"
                />
              </div>
            </div>
          </div>
        {/if}
      </li>
    {/each}
  </ul>
</div>

<GalleryPickerModal
  open={galleryPickerSlotId !== null}
  title={locale.t("generation.controlnet.pick_gallery_title")}
  onselect={handleGalleryPicked}
  onclose={() => (galleryPickerSlotId = null)}
/>
