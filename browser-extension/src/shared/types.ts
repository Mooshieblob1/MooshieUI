export type ExtensionImageTarget =
  | "picker"
  | "metadata"
  | "img2img"
  | "edit"
  | "inpaint"
  | "outpaint"
  | "controlnet"
  | "reference"
  | "style"
  | "character"
  | "video_first_frame"
  | "video_last_frame"
  | "video_reference"
  | "model3d"
  | "comic"
  | "tagger"
  | "gallery"
  | "editor";

export type ExtensionTextTarget =
  | "positive_append"
  | "positive_replace"
  | "negative_append"
  | "negative_replace"
  | "preset"
  | "wildcard"
  | "booru_tags";

export type ExtensionMediaTarget = "music_style" | "music_link" | "video_scene";

export interface ExtensionSettings {
  bridgeUrl: string;
  bridgeToken: string;
  badgesEnabled: boolean;
  badgeShowAllAi: boolean;
  disabledHosts: string[];
  civitaiButtonsEnabled: boolean;
  booruBarEnabled: boolean;
  dragDockEnabled: boolean;
  trustmarkAutoScan: boolean;
}

export interface BridgeStatusResponse {
  ok: boolean;
  app: string;
  version: string;
  bridge_version: number;
  mode: string;
  comfyui_connected: boolean;
  capabilities: {
    interrogator: boolean;
    watermark: boolean;
    quick_generate: boolean;
    setups_count: number;
  };
}

export interface BridgeQueueProgress {
  prompt_id: string;
  step: number;
  max_steps: number;
  node?: string | null;
  updated_ms: number;
}

export interface BridgeQueueResponse {
  ok: boolean;
  generating: boolean;
  queue_total: number;
  queued_prompt_ids: string[];
  current_progress: BridgeQueueProgress | null;
  latest_preview_prompt_id: string | null;
  active_jobs: Array<Record<string, unknown>>;
  recent_jobs: Array<Record<string, unknown>>;
}

export interface BridgeGalleryRecentItem {
  filename: string;
  is_video: boolean;
  created_at: number;
  size_bytes: number;
  thumbnail_url: string;
  file_url: string;
}

export interface BridgeDownloadStatus {
  filename: string;
  category: string;
  status: string;
  downloaded: number;
  total: number;
  error: string | null;
  updated_ms: number;
}

export interface BridgeModelCheckMatch {
  category: string;
  filename: string;
  match_type: string;
}

export interface BridgeModelCheckResponse {
  installed: boolean;
  matches: BridgeModelCheckMatch[];
}

export interface BridgeModelDownloadResponse {
  ok: boolean;
  status: string;
  filename: string;
  category: string;
  trigger_words: string[];
  preview_url: string | null;
}

export interface BridgeInterrogateTag {
  name: string;
  confidence: number;
  category?: string;
}

export interface BridgeInterrogateResponse {
  ok: boolean;
  prompt_string: string;
  result: {
    tags?: BridgeInterrogateTag[];
    artist_tags?: BridgeInterrogateTag[];
    character_tags?: BridgeInterrogateTag[];
    general_tags?: BridgeInterrogateTag[];
    rating_tags?: BridgeInterrogateTag[];
    prompt_string?: string;
  };
}

export interface BridgeGalleryLookupResponse {
  found: boolean;
  filename?: string | null;
  match_source?: string | null;
  watermark_id_hex?: string | null;
  metadata?: Record<string, string> | null;
  thumbnail_url?: string | null;
  file_url?: string | null;
}

export interface BridgeSetupEntry {
  model: string;
  mode: string;
  width: number;
  height: number;
  is_novelai: boolean;
  last_used_ms: number;
}

export interface BridgeJobSavedImage {
  filename: string;
  width?: number | null;
  height?: number | null;
}

export interface BridgeJobStatus {
  job_id: string;
  status: "queued" | "running" | "done" | "failed" | "cancelled";
  model: string;
  prompt: string;
  seed: string;
  width: number;
  height: number;
  images: BridgeJobSavedImage[];
  error?: string | null;
}

export interface BridgeMediaImportResponse {
  ok: boolean;
  target: string;
  temp_filename?: string | null;
  url?: string | null;
}

export interface TrustMarkInspectSummary {
  status: "mooshieui" | "third_party" | "none";
  mooshieIdHex: string | null;
  version: string | null;
}

export interface RecipeSummaryLora {
  name: string;
  modelWeight?: number;
  clipWeight?: number;
}

export interface RecipeSummary {
  tool: string;
  mooshieVersion?: string;
  mooshieSource?: string;
  backend?: string;
  positivePrompt?: string;
  negativePrompt?: string;
  model?: string;
  loras: RecipeSummaryLora[];
  seed?: string;
  steps?: string;
  cfg?: string;
  sampler?: string;
  scheduler?: string;
  size?: string;
}

export interface ImageInspectResult {
  url: string;
  format: string;
  dimensions: { width: number; height: number } | null;
  isMooshieUi: boolean;
  isAi: boolean;
  badgeLabel: string | null;
  carrier: "both" | "chunks" | "stealth_alpha" | "none";
  recoveredFromStealthOnly: boolean;
  iptcDisclosed: boolean;
  iptcSourceType: string | null;
  c2paPresent: boolean;
  stealthFound: boolean;
  mooshieVersion: string | null;
  mooshieSource: string | null;
  recipe: RecipeSummary | null;
  trustmark?: TrustMarkInspectSummary | null;
  galleryFilename?: string | null;
}

export type BooruSiteKind = "danbooru" | "gelbooru" | "safebooru" | "animadex";

export interface BooruTagGroups {
  artist: string[];
  character: string[];
  copyright: string[];
  general: string[];
  meta: string[];
}

export type BridgeOutcome<T> =
  | { ok: true; data: T }
  | {
      ok: false;
      code: "not_paired" | "offline" | "unauthorized" | "http_error" | "invalid_url";
      error: string;
      status?: number;
    };

export type BgMessage =
  | { type: "GET_SETTINGS" }
  | { type: "SAVE_SETTINGS"; settings: Partial<ExtensionSettings> }
  | { type: "TEST_CONNECTION" }
  | { type: "INSPECT_IMAGE_URL"; url: string }
  | {
      type: "SEND_IMAGE_URL";
      url: string;
      target: ExtensionImageTarget;
      pageTitle?: string;
      focus?: boolean;
    }
  | {
      type: "SEND_IMAGE_BASE64";
      imageBase64: string;
      filename?: string;
      mimeType?: string;
      target: ExtensionImageTarget;
      sourceUrl?: string;
      pageTitle?: string;
      focus?: boolean;
    }
  | {
      type: "SEND_TEXT";
      text: string;
      target: ExtensionTextTarget;
      negative?: string;
      name?: string;
      tags?: string[];
      sourceUrl?: string;
      focus?: boolean;
    }
  | { type: "INTERROGATE_URL"; url: string }
  | { type: "INTERROGATE_BASE64"; imageBase64: string }
  | {
      type: "CHECK_MODELS";
      hashes?: string[];
      filenames?: string[];
      civitaiModelId?: number;
      civitaiVersionId?: number;
    }
  | {
      type: "DOWNLOAD_MODEL";
      source: "civitai" | "huggingface" | "direct";
      civitaiModelId?: number;
      civitaiVersionId?: number;
      hfRepo?: string;
      hfPath?: string;
      category?: string;
      filename?: string;
      url?: string;
    }
  | { type: "GET_DOWNLOADS" }
  | { type: "GET_QUEUE" }
  | { type: "CANCEL_QUEUE"; promptId?: string; all?: boolean }
  | { type: "GET_RECENT_GALLERY"; limit?: number }
  | { type: "FETCH_BRIDGE_IMAGE"; path: string }
  | { type: "LOOKUP_GALLERY_URL"; url: string }
  | { type: "REVEAL_GALLERY"; filename: string }
  | { type: "START_REGION_SNIP" }
  | { type: "SCAN_TRUSTMARK_URL"; url: string }
  | { type: "LIST_SETUPS" }
  | {
      type: "QUICK_GENERATE";
      prompt: string;
      negativePrompt?: string;
      model?: string;
      width?: number;
      height?: number;
      steps?: number;
      cfg?: number;
      seed?: number;
    }
  | { type: "GET_JOB_STATUS"; jobId: string }
  | {
      type: "SEND_MEDIA";
      url: string;
      mediaKind: "audio" | "video";
      target: ExtensionMediaTarget;
      focus?: boolean;
    };

export type ContentMessage =
  | { type: "SETTINGS_UPDATED"; settings: ExtensionSettings }
  | {
      type: "SHOW_TOAST";
      level: "info" | "success" | "error";
      title: string;
      detail?: string;
    }
  | {
      type: "SHOW_TAG_RESULT";
      imageUrl: string;
      promptString: string;
      artistTags: string[];
      characterTags: string[];
      generalTags: string[];
    }
  | {
      type: "SHOW_GALLERY_MATCH";
      found: boolean;
      filename: string | null;
      matchSource: string | null;
      watermarkIdHex: string | null;
    }
  | {
      type: "SHOW_TRUSTMARK_RESULT";
      imageUrl: string;
      result: TrustMarkInspectSummary;
      galleryFilename: string | null;
    }
  | {
      type: "OPEN_REGION_SNIP";
      screenshotDataUrl: string;
    }
  | { type: "GET_LAST_CONTEXT_IMAGE" };
