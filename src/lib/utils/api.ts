import { authHeaders, getAuthToken, ipcInvoke, ipcListen, isBrowserMode, isTauri, responseErrorText } from "./ipc.js";
import { getLogSnapshot } from "./log-buffer.js";
import type { ExportFormat } from "./videoExport.js";
import type { ArchitectureSpec } from "./architectures.js";
import type { ChatMessage } from "./enhancerSession.js";
import { locale } from "../stores/locale.svelte.js";
import type { CoverTranscriptionStatus, MusicCapabilities, MusicJob, MusicParams, MusicStatus } from "../types/music.js";
import type { MeshCapabilities, MeshParams, SplatCapabilities, SplatJob, SplatParams, SplatStatus } from "../types/model3d.js";
import type { MusicTranscript } from "./musicReview.js";
import type { MusicLinkCapabilities, MusicLinkImport } from "./musicLink.js";
import type { ReferenceSong, MusicReferenceContext } from "../types/music.js";
import type {
  AlignEstimate,
  ClipInfo,
  DesignResponse,
  ElevenLabsSubscription,
  ElevenLabsVoice,
  KeyframeRequest,
  Moderated,
  SavedSceneClip,
  ScenePlan,
  SceneRequest,
  SpeechEstimate,
  TakeInfo,
  TakeRequest,
  VideoCapabilities,
  VoiceBrief,
} from "../types/scene.js";
import type { AudioStyleCapabilities, AudioStyleTarget, AudioStyleStatus } from "./musicAudioStyle.js";
import type {
  SemanticDownloadProgress,
  SemanticImageMap,
  SemanticIndexProgress,
  SemanticMatch,
  SemanticStatus,
  StitchCharacterPrRequest,
  StitchPrResult,
} from "../types/index.js";

export function getMusicAudioStyleCapabilities(): Promise<AudioStyleCapabilities> {
  return ipcInvoke("get_music_audio_style_capabilities");
}
export function analyzeMusicAudioStyle(audioBase64: string, target: AudioStyleTarget, backendId: string): Promise<string> {
  return ipcInvoke("analyze_music_audio_style", { audioBase64, target, backendId });
}
export function getMusicAudioStyle(jobId: string, cancel = false): Promise<AudioStyleStatus> {
  return ipcInvoke("get_music_audio_style", { jobId, cancel });
}
export function measureMusicLoudness(audioBase64: string): Promise<string> {
  return ipcInvoke("measure_music_loudness", { audioBase64 });
}

export function searchMusicReference(query: string): Promise<ReferenceSong[]> {
  return ipcInvoke("search_music_reference", { query });
}
export function getMusicReference(songId: number): Promise<MusicReferenceContext> {
  return ipcInvoke("get_music_reference", { songId });
}

export function getMusicLinkCapabilities(): Promise<MusicLinkCapabilities> {
  return ipcInvoke("get_music_link_capabilities");
}
export function prepareMusicLinkTools(): Promise<MusicLinkCapabilities> {
  return ipcInvoke("prepare_music_link_tools");
}
export function importMusicLink(url: string, query = ""): Promise<string> {
  return ipcInvoke("import_music_link", { url, query });
}
export function getMusicLinkImport(jobId: string, cancel = false): Promise<MusicLinkImport> {
  return ipcInvoke("get_music_link_import", { jobId, cancel });
}

export function getMusicReviewCapabilities(): Promise<boolean> {
  return ipcInvoke("get_music_review_capabilities");
}
export function transcribeMusicReview(audioBase64: string): Promise<MusicTranscript> {
  return ipcInvoke("transcribe_music_review", { audioBase64 });
}
export function hashMusicReviewAudio(audioBase64: string): Promise<string> {
  return ipcInvoke("hash_music_review_audio", { audioBase64 });
}

export function getCoverCapabilities(): Promise<{ configured: boolean; device?: string; error?: string; latest_job?: string }> {
  return ipcInvoke("get_cover_capabilities");
}
export function transcribeMusicCover(audioBase64: string, filename: string): Promise<string> {
  return ipcInvoke("transcribe_music_cover", { audioBase64, filename });
}
export function getCoverTranscription(jobId: string, cancel = false): Promise<CoverTranscriptionStatus> {
  return ipcInvoke("get_cover_transcription", { jobId, cancel });
}

export function transcribeMusicNative(audioBase64: string, filename: string, encoder: string, mode: "melody" | "full"): Promise<MusicJob> {
  return ipcInvoke("transcribe_music_native", { request: { audio_base64: audioBase64, filename, encoder, mode } });
}

export async function getMusicCapabilities(): Promise<MusicCapabilities> {
  return ipcInvoke("get_music_capabilities");
}

export async function generateMusic(params: MusicParams): Promise<MusicJob> {
  return ipcInvoke("generate_music", { params });
}

export async function getMusicStatus(job: MusicJob): Promise<MusicStatus> {
  return ipcInvoke("get_music_status", { promptId: job.prompt_id, workerId: job.worker_id });
}

export async function loadMusicAudio(job: MusicJob): Promise<string> {
  return ipcInvoke("load_music_audio", { promptId: job.prompt_id, workerId: job.worker_id });
}

export async function uploadMusicAudio(
  audioBase64: string,
  filename: string,
  workerId?: number | null,
): Promise<{ filename: string; worker_id: number }> {
  return ipcInvoke("upload_music_audio", {
    audioBase64,
    filename,
    ...(workerId != null ? { workerId } : {}),
  });
}

/** Desktop only: the path comes from the native Save dialog. */
export async function saveMusicAudio(audioBase64: string, path: string): Promise<void> {
  return ipcInvoke("save_music_audio", { audioBase64, path });
}

export async function getSplatCapabilities(): Promise<SplatCapabilities> {
  return ipcInvoke("get_splat_capabilities");
}

export async function generateSplat(params: SplatParams, imageBase64: string): Promise<SplatJob> {
  return ipcInvoke("generate_splat", { params, imageBase64 });
}

export async function getSplatStatus(job: Pick<SplatJob, "prompt_id" | "worker_id">): Promise<SplatStatus> {
  return ipcInvoke("get_splat_status", { promptId: job.prompt_id, workerId: job.worker_id });
}

/** The finished splat as a base64 binary PLY. */
export async function loadSplatPly(job: Pick<SplatJob, "prompt_id" | "worker_id">): Promise<string> {
  return ipcInvoke("load_splat_ply", { promptId: job.prompt_id, workerId: job.worker_id });
}

/** Desktop only: the path comes from the native Save dialog. */
export async function saveSplatFile(dataBase64: string, path: string): Promise<void> {
  return ipcInvoke("save_splat_file", { dataBase64, path });
}

export async function getMeshCapabilities(): Promise<MeshCapabilities> {
  return ipcInvoke("get_mesh_capabilities");
}

export async function generateMesh(params: MeshParams, imageBase64: string): Promise<SplatJob> {
  return ipcInvoke("generate_mesh", { params, imageBase64 });
}

export async function getMeshStatus(job: Pick<SplatJob, "prompt_id" | "worker_id">): Promise<SplatStatus> {
  return ipcInvoke("get_mesh_status", { promptId: job.prompt_id, workerId: job.worker_id });
}

/** The finished Pixal3D mesh as a base64 binary glTF (.glb). */
export async function loadMeshGlb(job: Pick<SplatJob, "prompt_id" | "worker_id">): Promise<string> {
  return ipcInvoke("load_mesh_glb", { promptId: job.prompt_id, workerId: job.worker_id });
}

/** Desktop only: write an exported .glb to a path from the native Save dialog. */
export async function saveMeshFile(dataBase64: string, path: string): Promise<void> {
  return ipcInvoke("save_mesh_file", { dataBase64, path });
}

export async function saveMusicFile(dataBase64: string, path: string): Promise<void> {
  return ipcInvoke("save_music_file", { dataBase64, path });
}
import type {
  AppConfig,
  CloudKeyStatus,
  KeyEnvStatus,
  CloudProviderId,
  GalleryImageEntry,
  GenerationMode,
  GenerationParams,
  GpuStats,
  GpuWorkerStatus,
  RemoteWorkerProbeResult,
  InterrogationResult,
  InterrogatorModelStatus,
  TagResult,
  TaggerPythonStatus,
  BatchZipEntry,
  LlmCatalogEntry,
  LlmHardware,
  LlmProviderState,
  LlmStatus,
  PromptRagResult,
  McpStatus,
  ExtensionBridgeStatus,
  NovelAiSubscription,
  OutputImage,
  PromptAssistantOpts,
  QueueInfo,
  SamplerInfo,
  SystemStats,
} from "../types/index.js";

let activeTargetWorkerId: number | null = null;

/** Sync the active target GPU worker so uploads/node checks hit that worker. */
export function setActiveTargetWorkerId(workerId: number | null) {
  activeTargetWorkerId = workerId;
}

export function getActiveTargetWorkerId(): number | null {
  return activeTargetWorkerId;
}

function resolveWorkerArg(workerId?: number | null): number | null {
  return workerId === undefined ? activeTargetWorkerId : workerId;
}

export async function getModels(
  category: string,
  workerId?: number | null,
): Promise<string[]> {
  const wid = resolveWorkerArg(workerId);
  return ipcInvoke("get_models", {
    category,
    ...(wid != null ? { workerId: wid } : {}),
  });
}

/** Registered model architectures (src-tauri/src/architectures). */
export async function listModelArchitectures(): Promise<ArchitectureSpec[]> {
  return ipcInvoke("list_model_architectures");
}

export async function getSamplers(workerId?: number | null): Promise<SamplerInfo> {
  const wid = resolveWorkerArg(workerId);
  return ipcInvoke("get_samplers", wid != null ? { workerId: wid } : {});
}

export async function getEmbeddings(workerId?: number | null): Promise<string[]> {
  const wid = resolveWorkerArg(workerId);
  return ipcInvoke("get_embeddings", wid != null ? { workerId: wid } : {});
}

export interface GenerateResponse {
  prompt_id: string;
  /** Decimal string — 63-bit seeds exceed JS's safe-integer range. */
  seed: string;
  queue_position?: number;
  queue_total?: number;
  /** GPU worker the prompt went to (desktop only; browser mode submits later). */
  worker_id?: number;
}

export async function generate(params: GenerationParams): Promise<GenerateResponse> {
  return ipcInvoke("generate", { params });
}

/**
 * NovelAI's answer to `generate`. There is no queue position: NovelAI requests
 * use no local GPU and so never enter the fair queue.
 */
export interface NovelAiGenerateResponse {
  prompt_id: string;
  /** Decimal string, matching `GenerateResponse.seed`. */
  seed: string;
}

/**
 * Start a NovelAI generation. Returns as soon as the request is accepted; the
 * work is reported through the same `comfyui:*` events a local generation uses.
 */
export async function novelaiGenerate(
  params: GenerationParams,
): Promise<NovelAiGenerateResponse> {
  return ipcInvoke("novelai_generate", { params });
}

/**
 * The six Director Tools, named by the `req_type` the endpoint expects.
 *
 * The wire names are used directly rather than mapped through friendlier
 * aliases, so there is exactly one spelling of each tool across the frontend,
 * the Rust command and the API.
 */
export type DirectorTool =
  | "bg-removal"
  | "lineart"
  | "sketch"
  | "colorize"
  | "emotion"
  | "declutter";

export interface NovelAiAugmentParams {
  tool: DirectorTool;
  /** Base64 PNG. A `data:` URI prefix is accepted and stripped in Rust. */
  image: string;
  /** Colorize and Emotion only, 0-5. Ignored by the other four. */
  defry?: number;
  /** Colorize and Emotion only: extra guidance for the result. */
  prompt?: string;
  /** Emotion only: the mood to apply, joined to `prompt` in Rust. */
  mood?: string;
}

export interface NovelAiAugmentResponse {
  prompt_id: string;
}

/**
 * Run a Director Tool over an image.
 *
 * Returns as soon as the request is accepted. The results arrive as
 * `comfyui:output_image` events under the returned prompt id, the same way a
 * generation's do, so they land in the session grid and the gallery without any
 * handling here. Background removal delivers more than one image.
 */
export async function novelaiAugment(
  params: NovelAiAugmentParams,
): Promise<NovelAiAugmentResponse> {
  return ipcInvoke("novelai_augment", { params });
}

/** Anlas balance and subscription tier. Throws when no API key is configured. */
export async function novelaiSubscription(): Promise<NovelAiSubscription> {
  return ipcInvoke("novelai_subscription", {});
}

export interface NovelAiCutoutResult {
  image: string;
  already_transparent: boolean;
  applied: boolean;
}

/** Cut out opaque background on a Precise Reference using local YOLO person segmentation. */
export async function novelaiCutoutReference(
  image: string,
  detectorModel?: string,
): Promise<NovelAiCutoutResult> {
  return ipcInvoke("novelai_cutout_reference", { image, detectorModel });
}

export async function novelaiStitchCharacterPrs(
  request: StitchCharacterPrRequest,
): Promise<{ stitch_id: string }> {
  return ipcInvoke("novelai_stitch_character_prs", { request });
}

export async function novelaiCancelStitchPr(stitchId: string): Promise<void> {
  return ipcInvoke("novelai_cancel_stitch_pr", { stitchId });
}

export async function novelaiTakeStitchPrResult(
  stitchId: string,
): Promise<StitchPrResult> {
  return ipcInvoke("novelai_take_stitch_pr_result", { stitchId });
}

/**
 * Store the NovelAI API key, or clear it with an empty string. Returns whether
 * a key is now configured.
 *
 * Deliberately not part of `updateConfig`: a config write that omits the key
 * preserves the stored one, so there would be no way to clear it.
 */
export async function setNovelaiApiKey(apiKey: string): Promise<boolean> {
  return ipcInvoke("set_novelai_api_key", { apiKey });
}

/** A saved NovelAI key as the UI sees it: a name and a hint, never the key. */
export interface NovelAiSavedKey {
  label: string;
  /** `…abcd`, or `env:NAME` for a variable reference. */
  hint: string;
  /** This is the key in use. */
  active: boolean;
}

export async function listNovelaiKeys(): Promise<NovelAiSavedKey[]> {
  return ipcInvoke("list_novelai_keys");
}

export async function saveNovelaiKey(label: string, apiKey: string): Promise<NovelAiSavedKey[]> {
  return ipcInvoke("save_novelai_key", { label, apiKey });
}

export async function deleteNovelaiKey(label: string): Promise<NovelAiSavedKey[]> {
  return ipcInvoke("delete_novelai_key", { label });
}

export async function useNovelaiKey(label: string): Promise<NovelAiSavedKey[]> {
  return ipcInvoke("use_novelai_key", { label });
}

/**
 * Store a cloud voice or video provider key, or clear it with an empty string.
 * Returns whether a key is now configured. Like the NovelAI key, a named
 * account stores its own key and never sees or uses the owner's.
 */
export async function setCloudApiKey(provider: CloudProviderId, apiKey: string): Promise<boolean> {
  return ipcInvoke("set_cloud_api_key", { provider, apiKey });
}

/** Which cloud providers the current account has a key for. Never returns a key. */
export async function cloudKeyStatus(): Promise<CloudKeyStatus> {
  return ipcInvoke("cloud_key_status", {});
}

/**
 * Which of the owner's key fields read from an environment variable, and
 * whether each is set. Names only; a named account gets `available: false`.
 */
export async function apiKeyEnvStatus(): Promise<KeyEnvStatus> {
  return ipcInvoke("api_key_env_status", {});
}

// --- Anime scene: ElevenLabs voice steps ---

export async function elevenlabsSubscription(): Promise<ElevenLabsSubscription> {
  return ipcInvoke("elevenlabs_subscription", {});
}

export async function elevenlabsListVoices(): Promise<ElevenLabsVoice[]> {
  return ipcInvoke("elevenlabs_list_voices", {});
}

/** Spends ElevenLabs credits. Call only after the user confirmed the estimate. */
export async function elevenlabsDesignVoice(request: {
  brief: VoiceBrief;
  preview_text: string;
  seed: number | null;
}): Promise<DesignResponse> {
  return ipcInvoke("elevenlabs_design_voice", { request });
}

/** Saves a preview as a voice on the account, using one voice slot. */
export async function elevenlabsSaveVoice(
  name: string,
  description: string,
  generatedVoiceId: string,
): Promise<ElevenLabsVoice> {
  return ipcInvoke("elevenlabs_save_voice", { name, description, generatedVoiceId });
}

/** Permanently deletes a voice from the ElevenLabs account. Confirm first. */
export async function elevenlabsDeleteVoice(voiceId: string): Promise<void> {
  return ipcInvoke("elevenlabs_delete_voice", { voiceId });
}

/** What rendering these takes would bill, skipping takes already on disk. Free. */
export async function sceneEstimateTakes(requests: TakeRequest[]): Promise<SpeechEstimate> {
  return ipcInvoke("scene_estimate_takes", { requests });
}

/** Spends ElevenLabs credits unless the take is cached. Confirm first. */
export async function sceneRenderTake(request: TakeRequest): Promise<Moderated<TakeInfo>> {
  return ipcInvoke("scene_render_take", { request });
}

/** Load a take already on disk. Never calls ElevenLabs. */
export async function sceneLoadTake(takeId: string): Promise<TakeInfo> {
  return ipcInvoke("scene_load_take", { takeId });
}

/** Generate a sound effect with ElevenLabs v3 (`eleven_text_to_sound_v3`). */
export async function sceneGenerateSfx(request: import("../types/scene.js").SfxRequest): Promise<Moderated<import("../types/scene.js").SfxClipData>> {
  return ipcInvoke("scene_generate_sfx", { request });
}

/** List saved sound effect clips for the active account. */
export async function sceneListSfx(): Promise<import("../types/scene.js").SfxClipSummary[]> {
  return ipcInvoke("scene_list_sfx");
}

/** Load a cached sound effect clip from disk. */
export async function sceneLoadSfx(clipId: string): Promise<import("../types/scene.js").SfxClipData> {
  return ipcInvoke("scene_load_sfx", { clipId });
}

/** Delete a cached sound effect clip from disk. */
export async function sceneDeleteSfx(clipId: string): Promise<void> {
  return ipcInvoke("scene_delete_sfx", { clipId });
}

// --- Anime scene: video step ---

/** Limits and options for every cloud video model. */
export async function sceneVideoCapabilities(): Promise<VideoCapabilities[]> {
  return ipcInvoke("scene_video_capabilities");
}

/** Timings, prompt and price for a scene. Spends nothing. */
export async function scenePlan(request: SceneRequest): Promise<ScenePlan> {
  return ipcInvoke("scene_plan", { request });
}

/** Start a paid scene render; returns its prompt id. Confirm the cost first. */
export async function sceneGenerate(request: SceneRequest): Promise<string> {
  return ipcInvoke("scene_generate", { request });
}

/** Start a NovelAI keyframe for one shot; returns its prompt id. Confirm the
 *  Anlas estimate first. */
export async function sceneKeyframe(request: KeyframeRequest): Promise<string> {
  return ipcInvoke("scene_keyframe", { request });
}

/** Pick up scenes left unfinished by a restart. Costs nothing. */
export async function sceneResumeJobs(): Promise<string[]> {
  return ipcInvoke("scene_resume_jobs");
}

/** What measuring mouth timing for these takes would cost. Calls no provider. */
export async function sceneEstimateAlignment(takeIds: string[]): Promise<AlignEstimate> {
  return ipcInvoke("scene_estimate_alignment", { takeIds });
}

/** Measure the mouth timing of takes not measured yet. Paid (ElevenLabs). */
export async function sceneAlignTakes(takeIds: string[]): Promise<number> {
  return ipcInvoke("scene_align_takes", { takeIds });
}

export async function sceneClipInfo(filename: string): Promise<ClipInfo> {
  return ipcInvoke("scene_clip_info", { filename });
}

/** Complete a draft clip at 1080p; returns the prompt id. Paid (fal.ai). */
export async function sceneUpgradeDraft(filename: string): Promise<string> {
  return ipcInvoke("scene_upgrade_draft", { filename });
}

/** Replace a clip's sound with the user's own voice track. Free and local. */
export async function sceneExactVoice(filename: string): Promise<SavedSceneClip> {
  return ipcInvoke("scene_exact_voice", { filename });
}

export interface ControlNetPreprocessorPreviewResponse {
  prompt_id: string;
}

export async function generateControlnetPreprocessorPreview(
  image: string,
  preprocessor: string,
  targetWorker?: number | null,
): Promise<ControlNetPreprocessorPreviewResponse> {
  const wid = resolveWorkerArg(targetWorker);
  return ipcInvoke("generate_controlnet_preprocessor_preview", {
    image,
    preprocessor,
    ...(wid != null ? { targetWorker: wid } : {}),
  });
}

export async function getHistory(promptId: string): Promise<Record<string, unknown>> {
  return ipcInvoke("get_history", { promptId });
}

export async function recoverPromptOutputs(
  promptId: string,
): Promise<{ images: Array<{ temp_filename: string }> }> {
  return ipcInvoke("recover_prompt_outputs", { promptId });
}

export async function getQueue(): Promise<QueueInfo> {
  return ipcInvoke("get_queue");
}

export async function interruptGeneration(promptId?: string): Promise<void> {
  return promptId
    ? ipcInvoke("interrupt_generation", { promptId })
    : ipcInvoke("interrupt_generation");
}

export async function deleteQueueItem(promptId: string): Promise<void> {
  return ipcInvoke("delete_queue_item", { promptId });
}

export async function clearAllQueues(): Promise<void> {
  return ipcInvoke("clear_all_queues");
}

export async function reorderQueueItem(
  promptId: string,
  newPosition: number
): Promise<void> {
  return ipcInvoke("reorder_queue_item", { promptId, newPosition });
}

export async function uploadImage(
  imagePath: string,
  allowLocalFallback = false,
  workerId?: number | null,
): Promise<{
  name: string;
  subfolder: string;
  type: string;
}> {
  const wid = resolveWorkerArg(workerId);
  return ipcInvoke("upload_image", {
    imagePath,
    allowLocalFallback,
    ...(wid != null ? { workerId: wid } : {}),
  });
}

export async function uploadImageBytes(
  imageBytes: number[],
  filename: string,
  allowLocalFallback = false,
  workerId?: number | null,
): Promise<{ name: string; subfolder: string; type: string }> {
  const wid = resolveWorkerArg(workerId);
  return ipcInvoke("upload_image_bytes", {
    imageBytes,
    filename,
    allowLocalFallback,
    ...(wid != null ? { workerId: wid } : {}),
  });
}

export async function uploadAudioBytes(
  audioBytes: number[],
  filename: string,
  workerId?: number | null,
): Promise<{ name: string; subfolder: string; type: string }> {
  const wid = resolveWorkerArg(workerId);
  return ipcInvoke("upload_audio_bytes", {
    audioBytes,
    filename,
    ...(wid != null ? { workerId: wid } : {}),
  });
}

export async function getOutputImage(
  filename: string,
  subfolder: string,
  promptId?: string,
): Promise<number[]> {
  return ipcInvoke("get_output_image", {
    filename,
    subfolder,
    ...(promptId != null ? { promptId } : {}),
  });
}

export async function getClientId(): Promise<string> {
  return ipcInvoke("get_client_id");
}

export type StartComfyuiResult = "spawned" | "already_running" | "skipped";

export async function startComfyui(): Promise<StartComfyuiResult> {
  return ipcInvoke("start_comfyui");
}

export async function stopComfyui(): Promise<void> {
  return ipcInvoke("stop_comfyui");
}

export interface ComfyUiVersionInfo {
  /** Version installed on disk, if detectable. */
  installed: string | null;
  /** The pinned ComfyUI tag this MooshieUI build targets (e.g. "v0.26.0"). */
  target: string;
  /** True when the installed version is older than the pinned target. */
  update_available: boolean;
  /**
   * True when a previous update moved the ComfyUI source but did not finish
   * reinstalling its Python dependencies. The version numbers can look current
   * while this is set, so `update_available` is forced true alongside it.
   */
  update_incomplete?: boolean;
}

export async function getComfyuiVersion(): Promise<ComfyUiVersionInfo> {
  return ipcInvoke("get_comfyui_version");
}

export interface ComfyUiUpdateResult {
  updated: boolean;
  /** The tag the install was moved to. */
  target_ref: string;
  /** "git-fetch" or "git-init" (zip install converted to a managed checkout). */
  method: string;
}

export interface ComfyUiSnapshotSummary {
  id: string;
  created_unix: number;
  comfyui_version: string | null;
  comfyui_commit: string;
  target_ref: string;
  package_count: number;
  custom_node_count: number;
}

export async function updateComfyui(): Promise<ComfyUiUpdateResult> {
  return ipcInvoke("update_comfyui");
}

export async function getComfyuiSnapshots(): Promise<ComfyUiSnapshotSummary[]> {
  return ipcInvoke("get_comfyui_snapshots");
}

export async function rollbackComfyui(snapshotId: string): Promise<ComfyUiUpdateResult> {
  return ipcInvoke("rollback_comfyui", { snapshotId });
}

export async function killPortProcess(): Promise<number> {
  return ipcInvoke("kill_port_process");
}

export async function checkServerHealth(): Promise<SystemStats> {
  return ipcInvoke("check_server_health");
}

export async function connectWs(): Promise<void> {
  return ipcInvoke("connect_ws");
}

export async function disconnectWs(): Promise<void> {
  return ipcInvoke("disconnect_ws");
}

export interface DownloadModelResult {
  status: "downloaded" | "deduplicated" | "reused";
  deduplicated: boolean;
  filename: string;
  existing_path?: string | null;
}

export async function downloadModel(
  url: string,
  category: string,
  filename: string,
  installDir?: string,
  expectedSha256?: string,
  workerId?: number | null,
): Promise<DownloadModelResult> {
  return ipcInvoke("download_model", {
    url,
    category,
    filename,
    installDir,
    expectedSha256,
    ...(workerId != null ? { workerId } : {}),
  });
}

/** Cancel an in-progress model download by filename. The backend deletes the partial file. */
export async function cancelDownload(
  filename: string,
  workerId?: number | null,
): Promise<void> {
  return ipcInvoke("cancel_download", {
    filename,
    ...(workerId != null ? { workerId } : {}),
  });
}

/**
 * Ask the backend for the real filename a download URL resolves to, read from the
 * server's Content-Disposition header (no file is downloaded). Returns null when
 * the server reports no usable name. Used to autopopulate the Model Hub direct
 * download filename, including for CivitAI links whose name is not in the URL.
 */
export async function resolveDownloadFilename(url: string): Promise<string | null> {
  return ipcInvoke("resolve_download_filename", { url });
}

export interface ModelInstallDir {
  path: string;
  label: string;
}

export interface ManagedModelFile {
  category: string;
  filename: string;
  directory: string;
  directory_label: string;
  path: string;
  size_bytes: number;
  modified_ms: number;
}

export async function getModelInstallDirs(
  category: string,
): Promise<ModelInstallDir[]> {
  return ipcInvoke("get_model_install_dirs", { category });
}

export async function listModelFiles(category: string): Promise<ManagedModelFile[]> {
  return ipcInvoke("list_model_files", { category });
}

export interface ManagedModelFolder {
  category: string;
  path: string;
  directory: string;
  directory_label: string;
}

/** Lists every subfolder (any depth, including empty ones) under a category's install dirs. */
export async function listModelFolders(category: string): Promise<ManagedModelFolder[]> {
  return ipcInvoke("list_model_folders", { category });
}

/** Creates a (possibly nested, e.g. "characters/anime") subfolder under a known install directory. */
export async function createModelFolder(
  category: string,
  directory: string,
  folderPath: string,
): Promise<void> {
  return ipcInvoke("create_model_folder", { category, directory, folderPath });
}

export async function deleteModelFile(
  category: string,
  filename: string,
  directory: string,
): Promise<void> {
  return ipcInvoke("delete_model_file", { category, filename, directory });
}

export async function moveModelFile(
  category: string,
  filename: string,
  sourceDirectory: string,
  targetDirectory: string,
  targetFilename?: string,
  targetCategory?: string,
): Promise<void> {
  return ipcInvoke("move_model_file", {
    category,
    filename,
    sourceDirectory,
    targetDirectory,
    targetFilename: targetFilename ?? filename,
    targetCategory: targetCategory ?? category,
  });
}

export async function openDirectory(path: string): Promise<void> {
  return ipcInvoke("open_directory", { path });
}

export async function findModelByHash(
  category: string,
  hash: string
): Promise<string | null> {
  return ipcInvoke("find_model_by_hash", { category, hash });
}

export async function hashModelFile(
  category: string,
  filename: string
): Promise<{ sha256: string; autov2: string }> {
  return ipcInvoke("hash_model_file", { category, filename });
}

export async function civitaiLookupHash(
  hash: string
): Promise<Record<string, unknown>> {
  return ipcInvoke("civitai_lookup_hash", { hash });
}

/** CivitAI image page URL or numeric image id. Returns API payload with `meta` when available. */
export async function civitaiLookupImage(
  imageRef: string,
): Promise<{ items?: Array<{ meta?: Record<string, unknown>; url?: string }> }> {
  return ipcInvoke("civitai_lookup_image", { imageRef });
}

export async function saveModelSidecarThumbnail(opts: {
  category: "checkpoints" | "loras";
  filename: string;
  imageUrl?: string;
  galleryFilename?: string;
}): Promise<void> {
  return ipcInvoke("save_model_sidecar_thumbnail", {
    category: opts.category,
    filename: opts.filename,
    imageUrl: opts.imageUrl,
    galleryFilename: opts.galleryFilename,
  });
}

/** CivitAI `baseModel` for a version hash, or null if not found / lookup failed. */
export async function lookupCivitaiBaseModel(hash: string): Promise<string | null> {
  try {
    const data = await civitaiLookupHash(hash);
    const bm = data.baseModel;
    return typeof bm === "string" ? bm : null;
  } catch {
    return null;
  }
}

export type CivitaiModelType =
  | "Checkpoint"
  | "LORA"
  | "Controlnet"
  | "Upscaler"
  | "VAE"
  | "TextualInversion";

export type CivitaiSort = "Highest Rated" | "Most Downloaded" | "Newest";

export type CivitaiPeriod = "AllTime" | "Month" | "Week" | "Day";

export type CivitaiFileFormat =
  | "SafeTensor"
  | "PickleTensor"
  | "GGUF"
  | "Diffusers"
  | "Core ML"
  | "ONNX"
  | "Other";

export type CivitaiModelStatus =
  | "Published"
  | "Draft"
  | "Training"
  | "Scheduled"
  | "Unpublished"
  | "UnpublishedViolation"
  | "GatherInterest"
  | "Deleted";

export interface CivitaiModelFile {
  name: string;
  sizeKB: number;
  downloadUrl: string;
  type: string;
  metadata?: Record<string, unknown>;
  hashes?: Record<string, string>;
}

export interface CivitaiModel {
  id: number;
  name: string;
  type: string;
  nsfw: boolean;
  /** Bitmask rating: 1 PG, 2 PG-13, 4 R, 8 X, 16 XXX. */
  nsfwLevel?: number;
  tags?: string[];
  creator?: { username: string; image?: string };
  stats?: { downloadCount?: number; thumbsUpCount?: number; commentCount?: number; rating?: number; ratingCount?: number };
  modelVersions: Array<{
    id: number;
    name: string;
    baseModel?: string;
    publishedAt?: string;
    files: CivitaiModelFile[];
    images: Array<{ url: string; nsfw?: string; width?: number; height?: number }>;
  }>;
}

export interface CivitaiSearchResponse {
  items: CivitaiModel[];
  metadata: {
    currentPage?: number;
    totalPages?: number;
    totalItems?: number;
    nextCursor?: string;
  };
}

export async function searchCivitaiModels(params: {
  query?: string;
  type?: string;
  baseModel?: string;
  fileFormat?: string;
  status?: string;
  sort?: string;
  period?: string;
  nsfw?: boolean;
  page?: number;
  cursor?: string;
  limit?: number;
  apiKey?: string;
}): Promise<CivitaiSearchResponse> {
  return ipcInvoke("civitai_search_models", { params });
}

export async function getCivitaiModel(
  modelId: number,
  apiKey?: string
): Promise<CivitaiModel> {
  return ipcInvoke("civitai_get_model", { modelId, apiKey });
}

export async function listCivitaiArchitectures(
  apiKey?: string
): Promise<string[]> {
  return ipcInvoke("civitai_list_architectures", { apiKey });
}

export type HfSortOption = "downloads" | "likes" | "lastModified" | "trendingScore";

export interface HfModelSummary {
  id: string;
  author: string;
  downloads: number;
  likes: number;
  last_modified: string | null;
  gated: boolean;
  tags: string[];
  pipeline_tag: string | null;
}

export interface HfRepoFile {
  path: string;
  filename: string;
  suggested_filename: string;
  size: number;
  sha256: string | null;
  is_model_file: boolean;
  suggested_category: string;
  download_url: string;
  already_installed: boolean;
  installed_path: string | null;
}

export interface HfRepoTree {
  repo_id: string;
  revision: string;
  gated: boolean;
  has_hf_token: boolean;
  has_masked_hashes: boolean;
  highlighted_file: string | null;
  author: string | null;
  downloads: number;
  likes: number;
  tags: string[];
  pipeline_tag: string | null;
  files: HfRepoFile[];
}

/** Store or clear the Hugging Face access token. Returns whether one is configured. */
export async function setHfToken(token: string): Promise<boolean> {
  return ipcInvoke("set_hf_token", { token });
}

/** Whether a Hugging Face access token is active (via config or environment). */
export async function hasHfToken(): Promise<boolean> {
  return ipcInvoke("has_hf_token", {});
}

export async function searchHuggingfaceModels(
  query: string,
  sort: HfSortOption = "downloads",
  limit = 24,
): Promise<HfModelSummary[]> {
  return ipcInvoke("search_huggingface_models", { query, sort, limit });
}

export async function listHuggingfaceRepoFiles(
  repoInput: string,
  revision?: string,
): Promise<HfRepoTree> {
  return ipcInvoke("list_huggingface_repo_files", { repoInput, revision });
}

export async function saveImageFile(
  imageBytes: number[],
  path: string
): Promise<void> {
  return ipcInvoke("save_image_file", { imageBytes, path });
}

export async function saveTextFile(
  content: string,
  path: string
): Promise<void> {
  return ipcInvoke("save_text_file", { content, path });
}

/**
 * Embed generation metadata into raw image bytes, returning bytes in the *same*
 * container format (PNG text chunk, JXL `xml ` box, or WebP EXIF/stealth alpha).
 */
export async function embedImageMetadataBytes(
  imageBytes: number[],
  metadata: Record<string, string>,
  metadataMode?: string
): Promise<number[]> {
  return ipcInvoke("embed_image_metadata_bytes", { imageBytes, metadata, metadataMode });
}

export async function saveToGallery(
  filename: string,
  subfolder: string,
  promptId: string,
  mode?: GenerationMode,
  metadata?: Record<string, string>,
  metadataMode?: string,
  watermark?: boolean,
): Promise<string> {
  return ipcInvoke("save_to_gallery", { filename, subfolder, promptId, mode, metadata, metadataMode, watermark });
}

/** One related tag: Danbooru category, and cosine similarity or times used together. */
export interface RelatedTag {
  name: string;
  category: number;
  score: number;
}

export interface RelatedTags {
  tag: string;
  danbooru: RelatedTag[];
  danbooru_error: string | null;
  gallery: RelatedTag[];
  gallery_images: number;
}

/** Tags related to one prompt tag, from Danbooru and from the gallery. */
export async function relatedTags(tag: string): Promise<RelatedTags> {
  return ipcInvoke("related_tags", { tag });
}

/** Eagle's version when it is running on this machine; rejects otherwise. */
export async function eagleStatus(): Promise<string> {
  return ipcInvoke("eagle_status");
}

/** Send gallery images to Eagle by file name. Resolves to how many Eagle added. */
export async function sendToEagle(filenames: string[]): Promise<number> {
  return ipcInvoke("send_to_eagle", { filenames });
}

export async function saveToGalleryBytes(
  imageBytes: number[],
  filename: string,
  promptId: string,
  mode?: GenerationMode,
  metadata?: Record<string, string>,
  metadataMode?: string,
  watermark?: boolean,
): Promise<string> {
  return ipcInvoke("save_to_gallery_bytes", { imageBytes, filename, promptId, mode, metadata, metadataMode, watermark });
}

export async function getMcpStatus(): Promise<McpStatus> {
  return ipcInvoke("get_mcp_status");
}

export async function setMcpSettings(
  enabled: boolean,
  port: number,
  extra: { tunnel?: boolean; publicUrl?: string } = {},
): Promise<McpStatus> {
  return ipcInvoke("set_mcp_settings", { enabled, port, ...extra });
}

export async function regenerateMcpToken(): Promise<McpStatus> {
  return ipcInvoke("regenerate_mcp_token");
}

export async function getExtensionBridgeStatus(): Promise<ExtensionBridgeStatus> {
  return ipcInvoke("get_extension_bridge_status");
}

export async function setExtensionBridgeSettings(
  enabled: boolean,
  port: number,
): Promise<ExtensionBridgeStatus> {
  return ipcInvoke("set_extension_bridge_settings", { enabled, port });
}

export async function regenerateExtensionBridgeToken(): Promise<ExtensionBridgeStatus> {
  return ipcInvoke("regenerate_extension_bridge_token");
}

export async function saveToGalleryTemp(
  tempFilename: string,
  filename: string,
  promptId: string,
  mode?: GenerationMode,
  metadata?: Record<string, string>,
  metadataMode?: string,
  watermark?: boolean,
): Promise<string> {
  return ipcInvoke("save_to_gallery_temp", { tempFilename, filename, promptId, mode, metadata, metadataMode, watermark });
}

/** Whether the invisible watermark's models are downloaded. */
export async function getWatermarkStatus(): Promise<boolean> {
  return ipcInvoke("get_watermark_status");
}

/** Download (about 65 MB, once) and load the invisible watermark's models. */
export async function prepareWatermark(): Promise<boolean> {
  return ipcInvoke("prepare_watermark");
}

export async function readImageMetadata(
  filename: string
): Promise<Record<string, string> | null> {
  return ipcInvoke("read_image_metadata", { filename });
}

export async function readImageMetadataBytes(
  imageBytes: number[]
): Promise<Record<string, string> | null> {
  return ipcInvoke("read_image_metadata_bytes", { imageBytes });
}

export async function readImageMetadataPath(
  path: string
): Promise<Record<string, string> | null> {
  return ipcInvoke("read_image_metadata_path", { path });
}

export interface ReleaseNote {
  version: string;
  body: string;
  published_at: string;
}

export async function fetchReleaseNotes(): Promise<ReleaseNote[]> {
  return ipcInvoke("fetch_release_notes");
}

export async function listGalleryImages(): Promise<string[]> {
  return ipcInvoke("list_gallery_images");
}

export async function listGalleryImageEntries(): Promise<GalleryImageEntry[]> {
  return ipcInvoke("list_gallery_image_entries");
}

export interface VisualDuplicateGroup {
  filenames: string[];
  max_distance: number;
}

export async function findGalleryVisualDuplicates(
  maxDistance?: number
): Promise<VisualDuplicateGroup[]> {
  return ipcInvoke(
    "find_gallery_visual_duplicates",
    maxDistance !== undefined ? { max_distance: maxDistance } : {}
  );
}

export interface ImportResult {
  imported: number;
  skipped: number;
  failed: number;
}

export async function importImageDirectory(directory: string): Promise<ImportResult> {
  return ipcInvoke("import_image_directory", { directory });
}

export async function loadGalleryImage(filename: string): Promise<number[]> {
  return ipcInvoke("load_gallery_image", { filename });
}

/** Load a gallery image transcoded to WebP for display (JXL → WebP in Rust). */
export async function loadGalleryImageDisplay(filename: string): Promise<number[]> {
  return ipcInvoke("load_gallery_image_display", { filename });
}

/** Load a gallery image encoded as PNG (JXL → PNG in Rust). Used for copy/save/download. */
export async function loadGalleryImagePng(filename: string): Promise<number[]> {
  return ipcInvoke("load_gallery_image_png", { filename });
}

/**
 * Copy a gallery file to `destPath`. Desktop only: browser mode downloads
 * straight from the gallery URL instead. Used by save-video-as, because an
 * mp4 is too large to return through IPC as a byte array.
 */
export async function copyGalleryFileTo(filename: string, destPath: string): Promise<void> {
  return ipcInvoke("copy_gallery_file_to", { filename, destPath });
}

/** Read a file from the temp_images directory by filename (no path traversal). */
export async function readTempImage(filename: string): Promise<number[]> {
  return ipcInvoke("read_temp_image", { filename });
}


export async function deleteGalleryImage(filename: string): Promise<void> {
  return ipcInvoke("delete_gallery_image", { filename });
}

export async function renameGalleryImage(oldFilename: string, newFilename: string): Promise<string> {
  return ipcInvoke("rename_gallery_image", { oldFilename, newFilename });
}

export async function copyImageToClipboard(filePath: string): Promise<void> {
  return ipcInvoke("copy_image_to_clipboard", { filePath });
}

export async function copyBytesToClipboard(bytes: number[], ext: string): Promise<void> {
  return ipcInvoke("copy_bytes_to_clipboard", { bytes, ext });
}

/** Copy a gallery image to the clipboard fully Rust-side (no image bytes cross IPC). */
export async function copyGalleryImageToClipboard(
  filename: string,
  metadata?: Record<string, string>,
  metadataMode?: string,
): Promise<void> {
  return ipcInvoke("copy_gallery_image_to_clipboard", { filename, metadata, metadataMode });
}

/**
 * Absolute host path of a gallery file, for desktop-only native actions. In
 * browser mode the server refuses it to regular accounts; use the gallery URL
 * or filename-based commands there instead.
 */
export async function getGalleryImagePath(filename: string): Promise<string> {
  return ipcInvoke("get_gallery_image_path", { filename });
}

// ---------------------------------------------------------------------------
// Storage management (browser mode only — uses direct HTTP endpoints)
// ---------------------------------------------------------------------------

export interface StorageImageInfo {
  filename: string;
  size_bytes: number;
  age_secs: number;
  expires_in_secs: number;
}

export interface StorageInfo {
  usage_bytes: number;
  limit_bytes: number;
  expiry_secs: number;
  image_count: number;
  images: StorageImageInfo[];
}

export async function getStorageInfo(): Promise<StorageInfo> {
  const { isBrowserMode, authHeaders } = await import("./ipc.js");
  if (!isBrowserMode) {
    // Desktop mode: no storage limits
    return { usage_bytes: 0, limit_bytes: 0, expiry_secs: 0, image_count: 0, images: [] };
  }
  const resp = await fetch("/internal-api/_storage/info", { headers: authHeaders() });
  if (!resp.ok) throw new Error(`Storage info request failed: ${resp.status}`);
  return resp.json();
}

export async function setStorageLimit(username: string, limitBytes: number): Promise<void> {
  const resp = await lanRequest("set_storage_limit", { username, limit_bytes: limitBytes });
  if (!resp.ok) {
    throw new Error(resp.data?.error || `Failed to set storage limit: ${resp.status}`);
  }
}

/** Read-only LAN settings actions; every other action is a POST. */
const LAN_GET_ACTIONS = new Set(["accounts", "lan_info", "lan_firewall"]);

/** Browser endpoint for a LAN settings action. */
function lanActionPath(action: string): string {
  if (action === "set_storage_limit") return "/internal-api/_storage/set_limit";
  if (action === "lan_firewall_allow") return "/internal-api/_auth/lan_firewall";
  return `/internal-api/_auth/${action}`;
}

export interface LanResponse {
  ok: boolean;
  status: number;
  data: any;
}

/**
 * A LAN settings call (addresses, firewall, accounts, storage limits). The
 * browser UI reaches the web server's `/internal-api` endpoints; the desktop
 * window runs the same handlers in-process through `lan_admin`, so LAN access
 * can be managed without switching to browser mode.
 */
export async function lanRequest(action: string, body?: unknown): Promise<LanResponse> {
  const { isBrowserMode, authHeaders, ipcInvoke } = await import("./ipc.js");
  if (!isBrowserMode) {
    const res = await ipcInvoke<{ status: number; data: unknown }>("lan_admin", {
      action,
      body: body ?? null,
    });
    return { ok: res.status >= 200 && res.status < 300, status: res.status, data: res.data ?? {} };
  }
  const isGet = LAN_GET_ACTIONS.has(action);
  const resp = await fetch(lanActionPath(action), {
    method: isGet ? "GET" : "POST",
    headers: isGet ? authHeaders() : authHeaders({ "Content-Type": "application/json" }),
    body: isGet ? undefined : JSON.stringify(body ?? {}),
  });
  const data = await resp.json().catch(() => ({}));
  return { ok: resp.ok, status: resp.status, data };
}

export interface ModelSpec {
  // Derived by the backend, not declared in the file.
  base_model?: string;
  family?: string;
  is_sdxl_like?: string;
  turbo_model_variant?: string;
  recommended_vae?: string;
  recommended_clip_model?: string;
  recommended_clip_type?: string;
  hash?: string;
  filename_family_mismatch?: string;
  gguf_architecture?: string;
  /**
   * Which loader the weights actually need, regardless of the folder the file is
   * in: `"checkpoint"` (baked CLIP + VAE) or `"diffusion_model"` (unet/DiT only).
   * Absent when detection was inconclusive.
   */
  model_kind?: string;
  /** How `model_kind` was determined: `"tensor_keys"`, `"gguf"`, or `"family"`. */
  model_kind_source?: string;
  /** `"true"` when the file carries a VAE but no text encoders (Stability's SD3 release files). */
  baked_vae?: string;
  /** "true" when `architecture` came from tensor-key inference, not the file. */
  architecture_inferred?: string;
  /** Comma-joined names of the `modelspec.*` fields actually declared in the file. */
  modelspec_keys?: string;
  header_v_pred?: string;
  // SAI ModelSpec fields (`modelspec.*`, prefix stripped).
  sai_model_spec?: string;
  architecture?: string;
  implementation?: string;
  title?: string;
  description?: string;
  author?: string;
  date?: string;
  hash_sha256?: string;
  license?: string;
  usage_hint?: string;
  /** base64 data URI. */
  thumbnail?: string;
  tags?: string;
  merged_from?: string;
  prediction_type?: string;
  predict_key?: string;
  resolution?: string;
  trigger_phrase?: string;
  preprocessor?: string;
  encoder_layer?: string;
  [key: string]: string | undefined;
}

export async function readModelSpec(
  category: string,
  filename: string
): Promise<ModelSpec | null> {
  return ipcInvoke("read_modelspec", { category, filename });
}

/** What a model file structurally is, from its header alone (never hashed). */
export type ModelKind = "checkpoint" | "diffusion_model" | "text_encoder" | "vae";

export async function detectModelKind(category: string, filename: string): Promise<ModelKind | null> {
  return ipcInvoke("detect_model_kind", { category, filename });
}

/**
 * Which of these LoRA filenames are MiniMax H3 video LoRAs, from their headers
 * (names alone with a remote ComfyUI). Never hashed, cheap enough to run on
 * every model refresh.
 */
export async function detectH3VideoLoras(
  filenames: string[],
  workerId?: number | null,
): Promise<string[]> {
  const wid = resolveWorkerArg(workerId);
  return ipcInvoke("detect_h3_video_loras", {
    filenames,
    ...(wid != null ? { workerId: wid } : {}),
  });
}

export interface LoraCivitaiImage {
  url: string;
  width?: number;
  height?: number;
  nsfw?: string;
}

export interface LoraCivitaiInfo {
  filename: string;
  hash?: string;
  family?: string;
  /** "data:<mime>;base64,..." for local sidecar, "https://..." for CivitAI, or undefined. */
  thumbnail_url?: string;
  civitai_name?: string;
  civitai_description?: string;
  civitai_model_id?: number;
  /** CivitAI rates the model as mature, so its page lives on civitai.red. */
  civitai_nsfw?: boolean;
  civitai_version_id?: number;
  civitai_base_model?: string;
  civitai_images: LoraCivitaiImage[];
  civitai_trigger_words: string[];
  civitai_download_count?: number;
  civitai_thumbs_up_count?: number;
  civitai_creator?: string;
  modelspec_title?: string;
  modelspec_author?: string;
  modelspec_architecture?: string;
  modelspec_trigger_phrase?: string;
  modelspec_description?: string;
  modelspec_tags?: string;
}

export interface CheckpointCivitaiInfo {
  filename: string;
  hash?: string;
  display_name?: string;
  base_model?: string;
  family?: string;
  /** "data:<mime>;base64,..." for local sidecar, "https://..." for CivitAI, or undefined. */
  thumbnail_url?: string;
  civitai_model_id?: number;
  /** CivitAI rates the model as mature, so its page lives on civitai.red. */
  civitai_nsfw?: boolean;
  civitai_version_id?: number;
  civitai_description?: string;
  civitai_images: LoraCivitaiImage[];
  civitai_download_count?: number;
  civitai_thumbs_up_count?: number;
  civitai_creator?: string;
  modelspec_title?: string;
  modelspec_author?: string;
  modelspec_architecture?: string;
  modelspec_description?: string;
  modelspec_tags?: string;
}

export async function getLoraCivitaiInfo(
  filename: string
): Promise<LoraCivitaiInfo> {
  return ipcInvoke("get_lora_civitai_info", { filename });
}

export async function getCheckpointCivitaiInfo(
  filename: string
): Promise<CheckpointCivitaiInfo> {
  return ipcInvoke("get_checkpoint_civitai_info", { filename });
}

export interface CivitaiBulkScanSummary {
  total: number;
  found: number;
  not_found: number;
  skipped: number;
  errors: number;
  cancelled: boolean;
}

/**
 * Start a bulk CivitAI hash scan across all local model categories.
 * Emits `comfyui:civitai_scan` events with progress; returns the final
 * summary when done (desktop only -- browser mode returns null immediately
 * and delivers progress via SSE).
 */
export async function civitaiBulkScan(
  force: boolean
): Promise<CivitaiBulkScanSummary | null> {
  return ipcInvoke("civitai_bulk_scan", { force });
}

/** Cancel an in-progress civitaiBulkScan. Safe to call at any time. */
export async function civitaiBulkScanCancel(): Promise<void> {
  return ipcInvoke("civitai_bulk_scan_cancel", {});
}

/**
 * Fetch a remote image through the Rust backend so CivitAI auth headers
 * are applied and the result is cached to disk per-user.
 * Returns a "data:<mime>;base64,..." string ready for use in <img src>.
 */
export async function fetchCachedImage(url: string): Promise<string> {
  return ipcInvoke("fetch_cached_image", { url });
}

/**
 * Is a ComfyUI node class registered? Pass `requiredInputs` when the class name
 * alone is ambiguous: ComfyUI lets a core node and a custom node claim the same
 * name (core wins), so the registered class can have an entirely different input
 * shape from the one the workflow builder emits.
 */
export async function checkNodeAvailable(
  nodeClass: string,
  requiredInputs?: string[],
  workerId?: number | null,
): Promise<boolean> {
  const wid = resolveWorkerArg(workerId);
  return ipcInvoke("check_node_available", {
    nodeClass,
    requiredInputs,
    ...(wid != null ? { workerId: wid } : {}),
  });
}

export async function isCustomNodeInstalled(nodeName: string): Promise<boolean> {
  return ipcInvoke("is_custom_node_installed", { nodeName });
}

export async function installCustomNode(gitUrl: string, nodeName: string): Promise<void> {
  return ipcInvoke("install_custom_node", { gitUrl, nodeName });
}

/**
 * Are the RIFE frame-interpolation nodes and the `rife49.pth` checkpoint both on
 * disk? A disk check rather than a stored flag, so deleting the pack or pointing
 * the app at a different ComfyUI install re-arms the installer.
 */
export async function isRifeInstalled(): Promise<boolean> {
  return ipcInvoke("is_rife_installed", {});
}

/** Clone the frame-interpolation pack and download its checkpoint. Reports through `install:progress`. */
export async function installRife(): Promise<void> {
  return ipcInvoke("install_rife", {});
}

/**
 * Queue a RIFE pass over a finished gallery clip. Returns the prompt id; the
 * smoothed clip arrives as a new gallery entry through the normal video output
 * path, so the source is never overwritten.
 */
export async function interpolateVideo(
  filename: string,
  multiplier: number,
  scaleFactor: number,
  fastMode: boolean,
  ensemble: boolean,
  engine: string = "rife",
): Promise<{ prompt_id: string }> {
  return ipcInvoke("interpolate_video", {
    filename,
    multiplier,
    scaleFactor,
    fastMode,
    ensemble,
    engine,
  });
}

export const RAFT_OPTICAL_FLOW_MODEL = {
  filename: "raft_large_C_T_SKHT_V2-ff5fadd5.safetensors",
  url: "https://huggingface.co/Comfy-Org/void-model/resolve/f9c9e565920002478ab9477f4c99c29c52d16db3/optical_flow/raft_large_C_T_SKHT_V2-ff5fadd5.safetensors",
  category: "optical_flow",
  sizeBytes: 21_060_840,
  sha256: "aac3561dbbb49a30853bc7d9bb1bf39ce59cc260f670911d43c900ba27a4a8bb",
} as const;

export type DeflickerDirection = "bidirectional" | "forward";

/**
 * Queue a ComfyUI core `VideoDeflicker` pass over a finished gallery clip.
 * The deflickered clip arrives as a new gallery entry through the normal video
 * output path, so the source clip is never overwritten.
 */
export async function deflickerVideo(
  filename: string,
  strength: number,
  direction: DeflickerDirection,
  threshold: number,
  opticalFlowModel?: string,
): Promise<{ prompt_id: string }> {
  return ipcInvoke("deflicker_video", {
    filename,
    strength,
    direction,
    threshold,
    opticalFlowModel,
  });
}

/**
 * Is the MiniMax-H3 Turbo node pack on disk? Only the pack: the adapter is a
 * regular LoRA download, so the panel checks `models.loras` for that half.
 */
export async function isH3TurboInstalled(): Promise<boolean> {
  return ipcInvoke("is_h3_turbo_installed", {});
}

/** Clone the MiniMax-H3 Turbo node pack. Reports through `install:progress`. */
export async function installH3Turbo(): Promise<void> {
  return ipcInvoke("install_h3_turbo", {});
}

/** VDN availability reported by the connected backend. */
export interface H3VdnStatus {
  precision: "bf16" | "int8";
  ready: boolean;
  node_loaded: boolean;
  can_install: boolean;
  download_bytes: number;
}

export async function getH3VdnStatus(precision: "bf16" | "int8" = "bf16"): Promise<H3VdnStatus> {
  return ipcInvoke("get_h3_vdn_status", { precision });
}

export async function installH3Vdn(precision: "bf16" | "int8" = "bf16"): Promise<void> {
  return ipcInvoke("install_h3_vdn", { precision });
}

/** Is the MiniMax-H3 TeaCache node pack on disk? */
export async function isH3TeacacheInstalled(): Promise<boolean> {
  return ipcInvoke("is_h3_teacache_installed", {});
}

/** Clone the MiniMax-H3 TeaCache node pack. Reports through `install:progress`. */
export async function installH3Teacache(): Promise<void> {
  return ipcInvoke("install_h3_teacache", {});
}

export async function installPipPackage(packageName: string): Promise<void> {
  return ipcInvoke("install_pip_package", { package: packageName });
}

export async function checkPythonImport(module: string): Promise<boolean> {
  return ipcInvoke("check_python_import", { module });
}

export interface BackendSupport {
  backend: string;
  supported: boolean;
  /** Reason code when unsupported: "no_nvidia_gpu" | "compute_capability" | "nvcc_missing" | "comfy_kitchen_unavailable". */
  reason: string | null;
  min_cc: number | null;
}

export interface AttentionBackendStatus {
  current: string;
  venv_packages: string[];
  compute_capability: number | null;
  os: string;
  nvcc_available: boolean;
  support: BackendSupport[];
}

export async function checkAttentionBackend(): Promise<AttentionBackendStatus> {
  return ipcInvoke("check_attention_backend");
}

export async function getComputeCapability(): Promise<number | null> {
  return ipcInvoke("get_compute_capability");
}

export async function installAttentionBackend(backend: string): Promise<void> {
  return ipcInvoke("install_attention_backend", { backend });
}

let configCache: AppConfig | null = null;
let configLoadPromise: Promise<AppConfig> | null = null;
let configUpdateChain: Promise<void> = Promise.resolve();
let pendingConfigWrite: AppConfig | null = null;

function cloneConfig(config: AppConfig): AppConfig {
  try {
    return structuredClone(config);
  } catch {
    // Fallback for non-cloneable reactive/proxy values.
    return JSON.parse(JSON.stringify(config)) as AppConfig;
  }
}

/** Last known config (clone). Used for instant settings UI on remount. */
export function getCachedConfig(): AppConfig | null {
  return configCache ? cloneConfig(configCache) : null;
}

export function primeConfigCache(config: AppConfig): void {
  configCache = cloneConfig(config);
}

async function flushPendingConfigWrite(): Promise<void> {
  while (pendingConfigWrite) {
    const toSave = cloneConfig(pendingConfigWrite);
    pendingConfigWrite = null;
    await ipcInvoke("update_config", { config: toSave });
    configCache = toSave;
  }
}

/**
 * The Linux package manager that owns this desktop install ("apt", "dnf",
 * "zypper" or "pacman"), or null when the in-app updater handles updates.
 * Desktop only.
 */
export async function getAppPackageManager(): Promise<string | null> {
  return ipcInvoke<string | null>("app_package_manager");
}

export async function getConfig(options?: { force?: boolean }): Promise<AppConfig> {
  const force = options?.force ?? false;
  if (!force && configCache) {
    return cloneConfig(configCache);
  }

  await configUpdateChain.catch((e) => { console.warn("Pending config write failed before read:", e); });

  if (!force && configLoadPromise) {
    return configLoadPromise.then((c) => cloneConfig(c));
  }

  const load = ipcInvoke<AppConfig>("get_config")
    .then((c) => {
      const plain = cloneConfig(c);
      configCache = plain;
      return plain;
    })
    .finally(() => {
      if (configLoadPromise === load) {
        configLoadPromise = null;
      }
    });

  configLoadPromise = load;
  return load.then((c) => cloneConfig(c));
}

export async function updateConfig(config: AppConfig): Promise<void> {
  const plain = cloneConfig(config);
  configCache = plain;
  pendingConfigWrite = plain;
  configUpdateChain = configUpdateChain
    .catch((e) => { console.warn("Config write chain error (previous write failed):", e); })
    .then(() => flushPendingConfigWrite());
  return configUpdateChain;
}

export async function getGalleryPath(): Promise<string> {
  return ipcInvoke("get_gallery_path");
}

export async function setGalleryPath(path: string): Promise<string> {
  return ipcInvoke("set_gallery_path", { path });
}

export async function interrogateImage(imageBase64: string): Promise<InterrogationResult> {
  return ipcInvoke("interrogate_image", { imageBase64 });
}

export async function interrogateImagePath(path: string): Promise<InterrogationResult> {
  return ipcInvoke("interrogate_image_path", { path });
}

export interface VideoExportResult {
  path: string;
  size_bytes: number;
  frame_count: number;
  /** 0-100, measured on the source frames. */
  seam_delta: number;
  /** What "auto" resolved to; echoes the request for the other modes. */
  applied_loop_mode: string;
  /**
   * Whether an audio track actually landed in the file. MP4 only, and asking is
   * not the same as getting: a source without audio degrades to a silent export
   * rather than failing.
   */
  has_audio: boolean;
}

export interface ExportCapability {
  available: boolean;
  reason: string | null;
  /** Whether this venv's PyAV can encode H.264. Gates the MP4 tab on its own. */
  mp4: boolean;
}

export async function exportVideoAnimation(args: {
  filename: string;
  format: ExportFormat;
  fps: number;
  width: number;
  quality: number;
  loopCount: number;
  loopMode: string;
  crossfadeFrames: number;
  keepAudio: boolean;
}): Promise<VideoExportResult> {
  return ipcInvoke("export_video_animation", {
    filename: args.filename,
    format: args.format,
    fps: args.fps,
    width: args.width,
    quality: args.quality,
    loopCount: args.loopCount,
    loopMode: args.loopMode,
    crossfadeFrames: args.crossfadeFrames,
    keepAudio: args.keepAudio,
  });
}

export async function probeVideoExport(): Promise<ExportCapability> {
  return ipcInvoke("probe_video_export", {});
}

export interface ExtractedVideoFrame {
  comfy_filename: string;
  preview_base64: string;
  width: number;
  height: number;
}

export interface ConcatVideosResult {
  filename: string;
}

export async function extractVideoFrame(
  filename: string,
  position: "first" | "last",
): Promise<ExtractedVideoFrame> {
  return ipcInvoke("extract_video_frame", { filename, position });
}

export async function concatGalleryVideos(
  filenames: string[],
): Promise<ConcatVideosResult> {
  return ipcInvoke("concat_gallery_videos", { filenames });
}

/**
 * Manually save a video output to the gallery (used when manualSaveMode is
 * active and the video was not auto-persisted). Returns the gallery filename.
 */
export async function saveVideoToGalleryManual(args: {
  videoPath: string;
  promptId: string;
  fps: number;
  frameCount: number;
  width: number;
  height: number;
}): Promise<string> {
  return ipcInvoke("save_video_to_gallery_manual", {
    videoPath: args.videoPath,
    promptId: args.promptId,
    fps: args.fps,
    frameCount: args.frameCount,
    width: args.width,
    height: args.height,
  });
}

export async function copyFileToClipboard(path: string): Promise<void> {
  return ipcInvoke("copy_file_to_clipboard", { path });
}

/**
 * Copy a file produced by the export pipeline to a caller-chosen destination.
 *
 * Desktop only: browser mode downloads straight from the export URL instead.
 * There is deliberately no webserver dispatch arm - this mirrors the reasoning
 * in copy_gallery_file_to, which is the exact analogue for gallery files.
 */
export async function copyFileTo(srcPath: string, destPath: string): Promise<void> {
  return ipcInvoke("copy_file_to", { srcPath, destPath });
}

/**
 * Browser-mode download URL for an export. The encode ran on the server, so the
 * browser fetches the produced file by basename out of the export temp dir.
 * A plain link cannot send an Authorization header, so the token rides along
 * as a query param, exactly like the gallery image URLs.
 */
export function exportDownloadUrl(path: string): string {
  const name = path.split(/[\\/]/).pop() ?? "";
  const base = `/internal-api/_export/${encodeURIComponent(name)}`;
  const token = getAuthToken();
  return token ? `${base}?token=${encodeURIComponent(token)}` : base;
}

export async function interrogateGalleryImage(filename: string): Promise<InterrogationResult> {
  return ipcInvoke("interrogate_gallery_image", { filename });
}

export async function interrogateClipboard(): Promise<InterrogationResult> {
  return ipcInvoke("interrogate_clipboard");
}

export async function listInterrogatorModels(): Promise<InterrogatorModelStatus[]> {
  return ipcInvoke("list_interrogator_models");
}

export async function deleteInterrogatorModel(modelId: string): Promise<void> {
  return ipcInvoke("delete_interrogator_model", { modelId });
}

/** Register a local folder as a custom tagger model. The folder must contain
 *  model.onnx and selected_tags.csv from a WD v3-family model. */
export async function addCustomInterrogatorModel(path: string): Promise<void> {
  return ipcInvoke("add_custom_interrogator_model", { path });
}

/** Remove a custom model registration from config without touching files. */
export async function removeCustomInterrogatorModel(id: string): Promise<void> {
  return ipcInvoke("remove_custom_interrogator_model", { id });
}

export async function taggerInterrogate(args: {
  modelId: string;
  imageBase64?: string;
  galleryFilename?: string;
  filePath?: string;
  floorThreshold?: number;
  detectArtists?: boolean;
  artistTopK?: number;
}): Promise<InterrogationResult> {
  return ipcInvoke("tagger_interrogate", args);
}

export async function taggerDetectArtists(args: {
  imageBase64?: string;
  galleryFilename?: string;
  filePath?: string;
  topK?: number;
}): Promise<TagResult[]> {
  return ipcInvoke("tagger_detect_artists", args);
}

export async function taggerDownloadModel(modelId: string): Promise<void> {
  return ipcInvoke("tagger_download_model", { modelId });
}

export async function taggerUnloadModels(): Promise<void> {
  return ipcInvoke("tagger_unload_models");
}

export async function taggerPythonStatus(): Promise<TaggerPythonStatus> {
  return ipcInvoke("tagger_python_status");
}

export async function taggerExportBatchZip(entries: BatchZipEntry[]): Promise<string> {
  return ipcInvoke("tagger_export_batch_zip", { entries });
}

export async function taggerBooruArtistInfo(
  names: string[],
  safebooru: boolean,
): Promise<Record<string, number>> {
  return ipcInvoke("tagger_booru_artist_info", { names, safebooru });
}

export async function taggerBooruArtistPreview(
  artist: string,
  safebooru: boolean,
): Promise<string | null> {
  return ipcInvoke("tagger_booru_artist_preview", { artist, safebooru });
}

export async function detectLlmHardware(): Promise<LlmHardware> {
  return ipcInvoke("detect_llm_hardware");
}

export async function listLlmCatalog(): Promise<LlmCatalogEntry[]> {
  return ipcInvoke("list_llm_catalog");
}

export async function llmStatus(): Promise<LlmStatus> {
  return ipcInvoke("llm_status");
}

export async function lookupPromptRag(query: {
  query: string;
  existing?: string;
  savedCharacterNames?: string[];
  includeArtists?: boolean;
  maxTags?: number;
  tier?: string;
}): Promise<PromptRagResult> {
  return ipcInvoke("lookup_prompt_rag", { query });
}

/** `select: false` installs without making it the prompt assistant model. */
export async function downloadLlmModel(id: string, variant: string, select = true): Promise<void> {
  await ipcInvoke("download_llm_model", { id, variant, select });
  configCache = null;
}

export async function deleteLlmModel(id: string): Promise<void> {
  await ipcInvoke("delete_llm_model", { id });
  configCache = null;
}

export async function unloadLlm(): Promise<void> {
  return ipcInvoke("unload_llm");
}

/**
 * Thrown by a prompt-assistant call whose `signal` was aborted. The caller asked
 * for it, so it is never worth a toast: check with `isLlmCancelled`.
 */
export class LlmCancelledError extends Error {
  constructor() {
    super("prompt_assistant.cancelled");
    this.name = "LlmCancelledError";
  }
}

export function isLlmCancelled(e: unknown): boolean {
  return e instanceof LlmCancelledError;
}

function newRequestId(): string {
  return (
    globalThis.crypto?.randomUUID?.() ??
    `${Date.now()}-${Math.random().toString(36).slice(2)}`
  );
}

/**
 * Stop the backend request tagged `requestId`. Fire and forget: the caller has
 * already moved on, and a cancel that fails only means the old request runs to
 * the end the way every request did before cancelling existed.
 */
function cancelLlmRequest(requestId: string): void {
  ipcInvoke("cancel_llm_request", { requestId }).catch((e) =>
    console.warn("[prompt-assistant] cancel failed", e),
  );
}

/**
 * Run a prompt-assistant command (enhance/compose/raw external call).
 *
 * Desktop (Tauri) calls the command synchronously — there is no proxy in front.
 * Browser mode is served through a reverse proxy (Cloudflare on the hosted
 * deployment) that aborts any request running past ~100s with a 524. Loading a
 * local LLM and generating can easily outlast that, so rather than block on the
 * POST body we fire the request with a correlation id and await the result over
 * the SSE event channel, which keep-alives and isn't bound by the proxy timeout.
 *
 * Aborting `signal` rejects at once with `LlmCancelledError` and tells the
 * backend to drop the request, which closes the provider connection (or kills
 * the sign-in companion) so the next request does not wait behind it.
 */
async function runPromptAssistant(
  command: "enhance_prompt" | "compose_prompt" | "call_external_llm" | "describe_image",
  args: Record<string, unknown>,
  signal?: AbortSignal,
): Promise<string> {
  if (signal?.aborted) throw new LlmCancelledError();
  if (!isBrowserMode && !signal) {
    return ipcInvoke<string>(command, args);
  }
  const requestId = newRequestId();
  return new Promise<string>((resolve, reject) => {
    let settled = false;
    let unlistenResult: (() => void) | null = null;
    let unlistenError: (() => void) | null = null;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const finish = (action: () => void) => {
      if (settled) return;
      settled = true;
      if (timer) clearTimeout(timer);
      unlistenResult?.();
      unlistenError?.();
      signal?.removeEventListener("abort", onAbort);
      action();
    };
    function onAbort() {
      if (settled) return;
      cancelLlmRequest(requestId);
      finish(() => reject(new LlmCancelledError()));
    }
    signal?.addEventListener("abort", onAbort, { once: true });

    if (!isBrowserMode) {
      // Desktop: the command answers directly; the id only names it for a cancel.
      ipcInvoke<string>(command, { ...args, requestId }).then(
        (text) => finish(() => resolve(text)),
        (err) =>
          finish(() =>
            reject(err instanceof Error ? err : new Error(String(err))),
          ),
      );
      return;
    }

    Promise.all([
      ipcListen("llm:result", (e: { payload: any }) => {
        if (e.payload?.request_id !== requestId) return;
        finish(() => resolve(String(e.payload.result ?? "")));
      }),
      ipcListen("llm:error", (e: { payload: any }) => {
        if (e.payload?.request_id !== requestId) return;
        finish(() =>
          reject(new Error(e.payload.error || "Prompt assistant failed")),
        );
      }),
    ])
      .then(([ur, ue]) => {
        // The request settled (or was cancelled) before listeners attached —
        // clean up immediately.
        if (settled) {
          ur();
          ue();
          return;
        }
        unlistenResult = ur;
        unlistenError = ue;
        // Guard against a dropped SSE result so the UI can't hang forever.
        timer = setTimeout(
          () => finish(() => reject(new Error("Prompt assistant timed out"))),
          5 * 60 * 1000,
        );
        // Kick off the job; the backend returns { queued: true } right away and
        // broadcasts the real result/error over SSE when generation completes.
        ipcInvoke(command, { ...args, requestId }).catch((err) =>
          finish(() =>
            reject(err instanceof Error ? err : new Error(String(err))),
          ),
        );
      })
      .catch((err) =>
        finish(() =>
          reject(err instanceof Error ? err : new Error(String(err))),
        ),
      );
  });
}

/**
 * Describe an interrogated image in words, as a natural-language prompt.
 * The external provider answers when one is set up, else an installed bundled
 * model that sees images; with neither, it fails with `no_vision_model`.
 */
export async function describeImage(imageToken: string, length: "short" | "detailed"): Promise<string> {
  return runPromptAssistant("describe_image", { imageToken, length });
}

/**
 * `imageData` is bare base64 reference images. Only an external provider sees
 * them; the bundled local model answers from the text alone.
 */
export async function enhancePrompt(
  prompt: string,
  family: string,
  opts?: PromptAssistantOpts,
  history: ChatMessage[] = [],
  imageData: string[] = [],
  signal?: AbortSignal,
): Promise<string> {
  return runPromptAssistant(
    "enhance_prompt",
    {
      prompt,
      family,
      opts,
      history,
      imageData: imageData.length > 0 ? imageData : undefined,
    },
    signal,
  );
}

export async function composePrompt(
  description: string,
  family: string,
  opts?: PromptAssistantOpts,
  history: ChatMessage[] = [],
  imageData: string[] = [],
  signal?: AbortSignal,
): Promise<string> {
  return runPromptAssistant(
    "compose_prompt",
    {
      description,
      family,
      opts,
      history,
      imageData: imageData.length > 0 ? imageData : undefined,
    },
    signal,
  );
}

/**
 * Current external LLM provider settings. The API key never crosses this
 * boundary — only whether one is configured.
 */
export async function getLlmProvider(): Promise<LlmProviderState> {
  return ipcInvoke("get_llm_provider");
}

/** Switch providers. Clears the stored key when the provider actually changes. */
export async function setLlmProvider(provider: string): Promise<LlmProviderState> {
  return ipcInvoke("set_llm_provider", { provider });
}

/** Store (or clear) the key in Rust config. An empty key disables the external path. */
export async function setLlmApiKey(apiKey: string): Promise<LlmProviderState> {
  return ipcInvoke("set_llm_api_key", { apiKey });
}

export async function setLlmModel(model: string): Promise<LlmProviderState> {
  return ipcInvoke("set_llm_model", { model });
}

/** Models tried, in order, when the configured one cannot answer. */
export async function setLlmFallbackModels(models: string[]): Promise<LlmProviderState> {
  return ipcInvoke("set_llm_fallback_models", { models });
}

/** Only meaningful for the self-hosted "custom" provider; the rest pin their own. */
export async function setLlmBaseUrl(baseUrl: string): Promise<LlmProviderState> {
  return ipcInvoke("set_llm_base_url", { baseUrl });
}

/** `GET {base_url}/models` against the configured provider, ids only. */
export async function listExternalLlmModels(): Promise<string[]> {
  return ipcInvoke("list_external_llm_models");
}

/**
 * OAuth sign-in. Resolves only once the user finishes, which for the xAI device
 * grant means after they approve the code, so this call stays open for minutes.
 *
 * OpenRouter and Nous use PKCE with a loopback redirect, so they are desktop
 * only: the listener binds on the machine running Rust, which in browser mode is
 * the server rather than the user's. `xai-oauth` has no redirect at all and
 * works in both, emitting its code over `llm:device_code`.
 */
export async function connectLlmOauth(provider: string): Promise<LlmProviderState> {
  return ipcInvoke("connect_llm_oauth", { provider });
}

export async function cancelLlmOauth(): Promise<void> {
  return ipcInvoke("cancel_llm_oauth");
}

/**
 * Store the xAI OAuth client id, and optionally a scope override.
 *
 * xAI allowlists client ids and issues them on request, and MooshieUI ships
 * none, so sign-in stays unavailable until whoever runs the install supplies
 * one. Empty scope means the backend default.
 */
export async function setLlmXaiClient(
  clientId: string,
  scope: string,
): Promise<LlmProviderState> {
  return ipcInvoke("set_llm_xai_client", { clientId, scope });
}

export async function getLlmPresets(
  forceRefresh = false,
): Promise<import("../types/index.js").LlmPresetManifest> {
  return ipcInvoke("get_llm_presets", { forceRefresh });
}

export async function applyOpenrouterPreset(
  presetId: import("../types/index.js").OpenRouterPresetId,
): Promise<LlmProviderState> {
  return ipcInvoke("apply_openrouter_preset", { presetId });
}

export async function checkOpenrouterKeyStatus(): Promise<
  import("../types/index.js").OpenRouterKeyStatus
> {
  return ipcInvoke("check_openrouter_key_status");
}

export async function checkComfyCreditsStatus(): Promise<
  import("../types/index.js").ComfyCreditsStatus
> {
  return ipcInvoke("check_comfy_credits_status");
}

export async function comfyVideoGenerate(params: GenerationParams): Promise<GenerateResponse> {
  return ipcInvoke<GenerateResponse>("comfy_video_generate", { params });
}

export async function comfyImageGenerate(params: GenerationParams): Promise<GenerateResponse> {
  return ipcInvoke<GenerateResponse>("comfy_image_generate", { params });
}

export async function setLlmExternalEnabled(enabled: boolean): Promise<LlmProviderState> {
  return ipcInvoke("set_llm_external_enabled", { enabled });
}


/**
 * Sampling for one `callExternalLlm` request. `temperature` replaces the
 * usual 0.7 (for jobs that should copy rather than create); `json` holds the
 * bundled local model to a JSON object reply. External providers only take
 * the temperature.
 */
export interface LlmSampling {
  temperature?: number;
  json?: boolean;
}

/**
 * One system+user turn against whichever backend is configured — the external
 * provider when one is set up, otherwise the bundled local model. Used by the
 * H3 prompt rewrite, which needs its own system prompt instead of the booru
 * grounding enhance/compose apply.
 *
 * Two ways to attach images, because the two callers hold them differently.
 * `imageFilename` names a frame already uploaded to ComfyUI's input folder: the
 * caller passes the name it already has rather than shipping megabytes of
 * base64 back across IPC to send it straight out again. `imageData` carries
 * raw base64 (no data: prefix needed), for the NovelAI reference images, which
 * never touch ComfyUI and so have no filename to name.
 *
 * Both end up in one list, filename first, capped at four in Rust. A model that
 * cannot see them still answers from the text.
 */
export async function callExternalLlm(
  system: string,
  prompt: string,
  maxTokens?: number,
  imageFilename?: string | null,
  imageData?: string[] | null,
  history: ChatMessage[] = [],
  signal?: AbortSignal,
  sampling?: LlmSampling,
  systemCachePrefix?: string,
): Promise<string> {
  return runPromptAssistant(
    "call_external_llm",
    {
      system,
      prompt,
      maxTokens,
      imageFilename: imageFilename || undefined,
      imageData: imageData && imageData.length > 0 ? imageData : undefined,
      history,
      temperature: sampling?.temperature,
      json: sampling?.json,
      systemCachePrefix: systemCachePrefix || undefined,
    },
    signal,
  );
}

export async function readClipboardImage(): Promise<number[]> {
  return ipcInvoke("read_clipboard_image");
}

/**
 * Read an image from the clipboard, with browser-mode fallback.
 * In Tauri: uses the native clipboard command.
 * In browser mode: uses the Web Clipboard API (navigator.clipboard.read()).
 * Returns raw image bytes as a number array.
 */
export async function readClipboardImageSafe(): Promise<number[]> {
  if (!isBrowserMode) {
    return readClipboardImage();
  }
  // Try the browser Clipboard API first (requires HTTPS or localhost)
  if (navigator.clipboard?.read) {
    try {
      const items = await navigator.clipboard.read();
      for (const item of items) {
        for (const type of item.types) {
          if (type.startsWith("image/")) {
            const blob = await item.getType(type);
            const buffer = await blob.arrayBuffer();
            return [...new Uint8Array(buffer)];
          }
        }
      }
    } catch {
      // Clipboard API blocked — fall through to server fallback
    }
  }
  // Fallback: ask the server to read from the host OS clipboard
  return readClipboardImage();
}

export async function exportLogs(destination: string): Promise<void> {
  await ipcInvoke("export_logs", {
    destination,
    frontendLogs: getLogSnapshot(),
  });
}

// Omitting `destination` returns the diagnostic text instead of writing a file.
// Used by the diagnostics copy button and error reports on desktop, and in
// browser mode where the backend has no meaningful local path to write to for a
// remote browser (the caller triggers a client-side download).
export async function exportLogsContent(): Promise<string> {
  const res = await ipcInvoke<{ content: string }>("export_logs", {
    frontendLogs: getLogSnapshot(),
  });
  return res.content;
}

// Recent log lines for the live terminal log panel. `source` is "comfyui"
// (ComfyUI stdout/stderr tail) or "app" (Rust ring buffer). Available on desktop
// and to admin/moderator users in browser mode.
export async function getLogs(source: "comfyui" | "app", lines?: number): Promise<string[]> {
  return await ipcInvoke<string[]>("get_logs", { source, lines });
}

/** Tell the desktop WebView whether the UI is resting, so it can trim memory.
 *  Browser mode has no native WebView to manage, so this does nothing there. */
export async function setUiResting(resting: boolean): Promise<void> {
  if (!isTauri || isBrowserMode) return;
  await ipcInvoke("set_ui_resting", { resting }).catch(() => {});
}

/** Drain any deep-link URL captured before the frontend mounted (desktop Tauri only). */
export async function takePendingDeepLink(): Promise<string | null> {
  if (!isTauri || isBrowserMode) return null;
  return ipcInvoke<string | null>("take_pending_deep_link").catch(() => null);
}

export interface LocalVideoServerInfo {
  base_url: string;
  token: string;
}

/**
 * Loopback HTTP media server for Linux desktop video playback.
 * WebKitGTK rejects custom URI schemes (`gallery://`) inside `<video>`, so
 * Linux desktop streams `.mp4` clips over a token-gated `127.0.0.1` server.
 * Returns null on Windows, macOS, and browser mode.
 */
export async function getLocalVideoServer(): Promise<LocalVideoServerInfo | null> {
  if (!isTauri || isBrowserMode) return null;
  return ipcInvoke<LocalVideoServerInfo | null>("get_local_video_server");
}

export async function getGpuStats(): Promise<GpuStats[]> {
  if (isTauri) {
    return ipcInvoke("get_gpu_stats");
  }
  if (!isBrowserMode) return [];
  const { getAuthToken, responseErrorText } = await import("./ipc.js");
  const headers: Record<string, string> = {};
  const token = getAuthToken();
  if (token) headers["Authorization"] = `Bearer ${token}`;
  const resp = await fetch("/internal-api/_gpu_stats", { headers });
  if (!resp.ok) throw new Error(await responseErrorText(resp));
  return resp.json();
}

export async function getGpuWorkers(): Promise<GpuWorkerStatus[]> {
  return ipcInvoke("get_gpu_workers");
}

export async function testRemoteWorker(
  url: string,
  authToken?: string | null,
): Promise<RemoteWorkerProbeResult> {
  const token = authToken?.trim();
  return ipcInvoke("test_remote_worker", {
    url,
    ...(token ? { authToken: token } : {}),
  });
}

export async function reconnectGpuWorker(workerId: number): Promise<GpuWorkerStatus> {
  return ipcInvoke("reconnect_gpu_worker", { workerId });
}

export async function parseColabPairing(
  raw: string,
): Promise<import("../types/index.js").ColabPairingPayload> {
  return ipcInvoke("parse_colab_pairing", { raw });
}

export async function getColabWorkerStatus(
  workerId: number,
): Promise<import("../types/index.js").ColabWorkerStatus> {
  return ipcInvoke("get_colab_worker_status", { workerId });
}

export async function setColabIdleTimeout(
  workerId: number,
  idleShutdownMinutes: number,
): Promise<import("../types/index.js").ColabWorkerStatus> {
  return ipcInvoke("set_colab_idle_timeout", { workerId, idleShutdownMinutes });
}

export async function stopColabWorker(workerId: number): Promise<void> {
  return ipcInvoke("stop_colab_worker", { workerId });
}
export interface H3UpscalerStatus {
  ready: boolean;
  nodes_ready: boolean;
  can_install: boolean;
  download_bytes: number;
}
export interface VideoDraftStatus {
  retained: boolean;
  available?: boolean;
  upscaler_ready?: boolean;
  /** The server's MooshieUI nodes can mask a frame range (MooshieH3RetakeMask). */
  retake_ready?: boolean;
  error?: string;
  draft?: { width: number; height: number; frames: number; bytes: number };
}
export const getH3UpscalerStatus = () => ipcInvoke<H3UpscalerStatus>("get_h3_upscaler_status");
export const installH3Upscaler = () => ipcInvoke<H3UpscalerStatus>("install_h3_upscaler");
export const getVideoDraftStatus = (filename: string) => ipcInvoke<VideoDraftStatus>("get_video_draft_status", { filename });
export const deleteVideoDraft = (filename: string) => ipcInvoke<void>("delete_video_draft", { filename });
export const refineVideoDraft = (filename: string, steps: number, sigma: number) =>
  ipcInvoke<{ prompt_id: string }>("refine_video_draft", { filename, steps, sigma });
/** Regenerate pixel frames [startFrame, endFrame) of a retained draft, keeping its audio. */
export const retakeVideoDraft = (filename: string, startFrame: number, endFrame: number, steps: number) =>
  ipcInvoke<{ prompt_id: string }>("retake_video_draft", { filename, startFrame, endFrame, steps });

// --- Wildcard files (<app data>/wildcards) ---

export interface WildcardListing {
  dir: string;
  files: Array<{ path: string; content: string }>;
  truncated: boolean;
}

export async function listWildcards(): Promise<WildcardListing> {
  return ipcInvoke("list_wildcards");
}

export async function saveWildcard(path: string, content: string): Promise<void> {
  return ipcInvoke("save_wildcard", { path, content });
}

export async function deleteWildcard(path: string): Promise<void> {
  return ipcInvoke("delete_wildcard", { path });
}

// --- Single-ZIP Backup & Restore ---

export interface BackupCounts {
  characters: number;
  prompt_presets: number;
  enhance_recipes?: number;
  styles: number;
  lora_presets: number;
  lora_triggers: number;
  profiles: number;
  artist_favourites: number;
  prompt_history: number;
  comic_books: number;
  generation_tabs: number;
  wildcards: number;
}

export interface BackupManifest {
  schema_version: number;
  app_version: string;
  exported_at: string;
  username: string;
  includes_config: boolean;
  counts: BackupCounts;
}

export interface BackupBundleInput {
  user_prefs: Record<string, unknown>;
  local_extras: Record<string, unknown>;
}

export interface BackupInspection {
  manifest: BackupManifest;
  user_prefs: Record<string, unknown>;
  local_extras: Record<string, unknown>;
  has_app_config: boolean;
  machine_local_paths: string[];
  wildcard_paths: string[];
}

export interface ApplyBackupAdminOptions {
  apply_app_config: boolean;
  include_machine_local_paths: boolean;
  apply_wildcards: boolean;
  replace_wildcards: boolean;
}

export interface ApplyBackupAdminResult {
  config_applied: boolean;
  wildcards_written: number;
}

async function parseBackupApiError(resp: Response): Promise<string> {
  const raw = await responseErrorText(resp);
  try {
    const parsed = JSON.parse(raw) as { error?: unknown };
    if (typeof parsed?.error === "string" && parsed.error) return parsed.error;
  } catch {
    // Plain text / sanitized HTML error message.
  }
  return raw;
}

export async function exportBackupZip(
  destPath: string,
  bundle: BackupBundleInput,
  includeAdminData: boolean,
): Promise<BackupManifest> {
  return ipcInvoke<BackupManifest>("export_backup_zip", {
    destPath,
    bundle,
    includeAdminData,
  });
}

export async function exportBackupZipBlob(
  bundle: BackupBundleInput,
  includeAdminData: boolean,
): Promise<{ blob: Blob; filename: string }> {
  const resp = await fetch("/internal-api/_backup/export", {
    method: "POST",
    headers: authHeaders({ "Content-Type": "application/json" }),
    body: JSON.stringify({ bundle, include_admin_data: includeAdminData }),
  });
  if (!resp.ok) throw new Error(await parseBackupApiError(resp));
  const cd = resp.headers.get("content-disposition") ?? "";
  const match = cd.match(/filename="([^"]+)"/i);
  const date = new Date().toISOString().slice(0, 10);
  const filename = match?.[1] || `mooshieui-backup-${date}.zip`;
  return { blob: await resp.blob(), filename };
}

export async function inspectBackupZip(srcPath: string): Promise<BackupInspection> {
  return ipcInvoke<BackupInspection>("inspect_backup_zip", { srcPath });
}

export async function inspectBackupZipFile(file: File): Promise<BackupInspection> {
  const resp = await fetch("/internal-api/_backup/inspect", {
    method: "POST",
    headers: authHeaders({ "Content-Type": "application/zip" }),
    body: file,
  });
  if (!resp.ok) throw new Error(await parseBackupApiError(resp));
  return resp.json();
}

export async function applyBackupAdminData(
  srcPath: string,
  opts: ApplyBackupAdminOptions,
): Promise<ApplyBackupAdminResult> {
  return ipcInvoke<ApplyBackupAdminResult>("apply_backup_admin_data", { srcPath, opts });
}

export async function applyBackupAdminDataFile(
  file: File,
  opts: ApplyBackupAdminOptions,
): Promise<ApplyBackupAdminResult> {
  const params = new URLSearchParams({
    apply_app_config: String(opts.apply_app_config),
    include_machine_local_paths: String(opts.include_machine_local_paths),
    apply_wildcards: String(opts.apply_wildcards),
    replace_wildcards: String(opts.replace_wildcards),
  });
  const resp = await fetch(`/internal-api/_backup/apply_admin?${params.toString()}`, {
    method: "POST",
    headers: authHeaders({ "Content-Type": "application/zip" }),
    body: file,
  });
  if (!resp.ok) throw new Error(await parseBackupApiError(resp));
  return resp.json();
}

export async function semanticStatus(): Promise<SemanticStatus> {
  return ipcInvoke<SemanticStatus>("semantic_status");
}

export async function semanticDownloadModel(): Promise<void> {
  return ipcInvoke<void>("semantic_download_model");
}

export async function semanticStartIndex(): Promise<void> {
  return ipcInvoke<void>("semantic_start_index");
}

export async function semanticCancelIndex(): Promise<void> {
  return ipcInvoke<void>("semantic_cancel_index");
}

export async function semanticSearchText(
  query: string,
  limit?: number,
): Promise<SemanticMatch[]> {
  return ipcInvoke<SemanticMatch[]>("semantic_search_text", { query, limit });
}

export async function semanticSearchImage(opts: {
  galleryPath?: string;
  imageBase64?: string;
  limit?: number;
}): Promise<SemanticMatch[]> {
  return ipcInvoke<SemanticMatch[]>("semantic_search_image", {
    galleryPath: opts.galleryPath,
    imageBase64: opts.imageBase64,
    limit: opts.limit,
  });
}

export async function semanticImageMap(): Promise<SemanticImageMap> {
  return ipcInvoke<SemanticImageMap>("semantic_image_map");
}

export function onSemanticDownloadProgress(
  callback: (progress: SemanticDownloadProgress) => void,
): Promise<() => void> {
  return ipcListen("semantic:download_progress", (event) => {
    callback(event.payload as SemanticDownloadProgress);
  });
}

export function onSemanticIndexProgress(
  callback: (progress: SemanticIndexProgress) => void,
): Promise<() => void> {
  return ipcListen("semantic:index_progress", (event) => {
    callback(event.payload as SemanticIndexProgress);
  });
}

export interface Sam3Point {
  x: number;
  y: number;
}

export interface Sam3MaskResult {
  mask_base64: string;
  width: number;
  height: number;
}

export async function sam3SegmentImage(params: {
  imageBase64: string;
  positivePoints: Sam3Point[];
  negativePoints: Sam3Point[];
  textPrompt?: string | null;
  threshold?: number;
  modelName?: string | null;
  workerId?: number | null;
}): Promise<Sam3MaskResult> {
  const wid = resolveWorkerArg(params.workerId);
  return ipcInvoke<Sam3MaskResult>("sam3_segment_image", {
    imageBase64: params.imageBase64,
    positivePoints: params.positivePoints,
    negativePoints: params.negativePoints,
    textPrompt: params.textPrompt ?? null,
    threshold: params.threshold ?? null,
    modelName: params.modelName ?? null,
    ...(wid != null ? { workerId: wid } : {}),
  });
}

export interface BgRemovalStatus {
  available: boolean;
  missing_nodes: string[];
  models: string[];
  has_birefnet: boolean;
}

export interface BgRemovalResult {
  image_base64: string;
  width: number;
  height: number;
  model: string;
  gallery_filename?: string | null;
}

export async function getBgRemovalStatus(): Promise<BgRemovalStatus> {
  return ipcInvoke<BgRemovalStatus>("get_bg_removal_status");
}

export async function removeBackgroundImage(params: {
  galleryFilename?: string;
  inputBase64?: string;
  model?: string;
  resolution?: number;
  saveToGallery?: boolean;
}): Promise<BgRemovalResult> {
  return ipcInvoke<BgRemovalResult>("remove_background_image", {
    galleryFilename: params.galleryFilename ?? null,
    inputBase64: params.inputBase64 ?? null,
    model: params.model ?? null,
    resolution: params.resolution ?? null,
    saveToGallery: params.saveToGallery ?? false,
  });
}
