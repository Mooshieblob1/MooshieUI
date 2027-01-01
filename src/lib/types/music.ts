export interface ReferenceSong {
  id: number;
  title: string;
  artist: string;
  album: string;
  genre: string;
  year: string;
  duration_seconds: number | null;
  url: string;
}
export interface MusicReferenceContext {
  song: ReferenceSong;
  sources: { title: string; url: string; text: string }[];
}
export interface MusicReferenceDraft {
  style: string;
  estimates: string[];
}

export type MusicEngine = "yue2" | "ace_music_flash" | "ace_step_15" | "minimax_music_3";

export type AceEditMode = "generate" | "cover" | "repaint" | "extend";

export interface MusicLoraParam {
  name: string;
  strength_model: number;
  strength_clip: number;
}

export interface MusicParams {
  engine?: MusicEngine;
  title?: string;
  checkpoint: string;
  style: string;
  lyrics: string;
  planning: "full" | "melody" | "off";
  abc: string;
  cover?: boolean;
  max_duration: number;
  steps: number;
  seed: string;
  task?: "audio" | "plan";
  sampling?: MusicSampling;
  lineage?: MusicLineage;
  text_encoder?: string | null;
  text_encoder_2?: string | null;
  vae?: string | null;
  bpm?: number;
  timesignature?: "2" | "3" | "4" | "6";
  language?: string;
  keyscale?: string;
  generate_audio_codes?: boolean;
  dit_cfg?: number | null;
  render_with_yue2?: boolean;
  yue2_checkpoint?: string | null;
  audio_encoder?: string | null;
  edit_mode?: AceEditMode;
  source_audio?: string | null;
  reference_timbre_audio?: string | null;
  denoise?: number | null;
  repaint_start_sec?: number | null;
  repaint_end_sec?: number | null;
  extend_seconds?: number | null;
  loras?: MusicLoraParam[];
}

export interface MusicSampling {
  temperature: number;
  top_p: number;
  top_k: number;
  repetition_penalty: number;
  cfg_scale: number;
  max_abc_tokens: number;
}

export interface MusicLineage {
  project_id: string;
  parent_id?: string;
  change?: string;
  comparison?: { match: boolean; differences: string[]; constraints: string[] };
  candidate_group?: string;
  candidate_index?: number;
}

export interface MusicMetadata {
  abc_truncated: boolean | null;
  semantic_truncated: boolean | null;
  score_source: "generated" | "provided" | "transcribed" | "none" | null;
  engine?: MusicEngine | null;
  abc_tokens?: number | null;
  semantic_frames?: number | null;
  generated_seconds?: number | null;
  cfg_scale?: number | null;
}

export interface MusicPlan extends MusicJob {
  abc: string;
  params: MusicParams;
  metadata?: MusicMetadata;
  createdAt: number;
}

export interface MusicBatch {
  id: string;
  params: MusicParams;
  createdAt: number;
  attempts: { seed: string; status: "pending" | "running" | "completed" | "failed" | "cancelled"; prompt_id?: string; error?: string }[];
}

export interface MusicResult extends MusicJob {
  filename: string;
  abc: string;
  params: MusicParams;
  title?: string;
  createdAt?: number;
  duration?: number;
  saved?: boolean;
  alignment?: import("../utils/lyricTiming.js").LyricAlignment;
  review?: import("../utils/musicReview.js").MusicReviewRecord;
  metadata?: MusicMetadata;
}

export interface MusicPlaylist {
  id: string;
  name: string;
  songIds: string[];
  createdAt: number;
}

export interface MusicJob {
  prompt_id: string;
  worker_id: number;
  seed: string;
  kind?: "audio" | "plan" | "transcription";
  backend?: string;
}

export interface MusicWorkerCapabilities {
  worker_id: number;
  missing_nodes: string[];
  checkpoints: string[];
  extended: boolean;
  cover_missing_nodes: string[];
  audio_encoders: string[];
  ace_music_flash_missing_nodes?: string[];
  ace_music_flash_checkpoints?: string[];
  ace_flash_yue2_bridge_missing_nodes?: string[];
  ace_step_15_missing_nodes?: string[];
  ace_step_15_edit_missing_nodes?: string[];
  ace_step_15_checkpoints?: string[];
  ace_step_15_diffusion_models?: string[];
  ace_step_15_text_encoders?: string[];
  ace_step_15_vaes?: string[];
  minimax_music_3_missing_nodes?: string[];
  minimax_music_3_diffusion_models?: string[];
  minimax_music_3_text_encoders?: string[];
  minimax_music_3_vaes?: string[];
}

export interface MusicCapabilities {
  missing_nodes: string[];
  checkpoints: string[];
  extended?: boolean;
  cover_missing_nodes?: string[];
  audio_encoders?: string[];
  ace_music_flash_missing_nodes?: string[];
  ace_music_flash_checkpoints?: string[];
  ace_flash_yue2_bridge_missing_nodes?: string[];
  ace_step_15_missing_nodes?: string[];
  ace_step_15_edit_missing_nodes?: string[];
  ace_step_15_checkpoints?: string[];
  ace_step_15_diffusion_models?: string[];
  ace_step_15_text_encoders?: string[];
  ace_step_15_vaes?: string[];
  minimax_music_3_missing_nodes?: string[];
  minimax_music_3_diffusion_models?: string[];
  minimax_music_3_text_encoders?: string[];
  minimax_music_3_vaes?: string[];
  workers?: MusicWorkerCapabilities[];
}

export interface CoverTranscriptionStatus {
  status: "running" | "completed" | "error" | "cancelled";
  abc?: string;
  warnings?: string[];
  error?: string;
  kind?: "audio" | "plan" | "transcription";
  metadata?: MusicMetadata;
}

export interface MusicStatus {
  status: "queued" | "running" | "completed" | "error" | "missing";
  filename?: string;
  abc?: string;
  error?: string;
  kind?: "audio" | "plan" | "transcription";
  metadata?: MusicMetadata;
}

export type MusicStage = "prepare" | "score" | "compose" | "render" | "decode" | "save" | "retrieve";

export interface MusicExecutionEvent {
  prompt_id?: string;
  node?: string | null;
  value?: number;
  max?: number;
  position?: number;
  exception_message?: string;
  nodes?: string[] | Record<string, { state?: string; value?: number; max?: number }>;
}
