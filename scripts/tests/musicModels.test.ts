import { describe, it } from "node:test";
import assert from "node:assert/strict";

import {
  ACE_KEYSCALES,
  ACE_LANGUAGES,
  ACE_STEP_15_4B_ENCODER_FILE,
  ACE_STEP_15_AIO_FILE,
  ACE_STEP_15_SPLIT_TURBO_FILES,
  ACE_TIME_SIGNATURES,
  MINIMAX_MUSIC_3_FP16_DIT_FILE,
  MINIMAX_MUSIC_3_INT8_FILES,
  YUE2_DOWNLOADS,
  aceStepModelOptions,
  defaultDitCfgForEngine,
  defaultStepsForEngine,
  engineMaxDuration,
  engineMissingNodes,
  isAceStepAioCheckpoint,
  isLocalEngineReady,
  musicEngineLabel,
  normalizeMusicEngine,
  pickPreferredAceEncoders,
  pickPreferredMinimaxEncoder,
} from "../../src/lib/utils/musicModels.js";
import type { MusicCapabilities } from "../../src/lib/types/music.js";

function sampleCaps(): MusicCapabilities {
  return {
    missing_nodes: [],
    checkpoints: ["yue2_3b_bf16.safetensors"],
    ace_step_15_missing_nodes: [],
    ace_step_15_checkpoints: ["ace_step_1.5_turbo_aio.safetensors"],
    ace_step_15_diffusion_models: ["acestep_v1.5_turbo.safetensors"],
    ace_step_15_text_encoders: [
      "qwen_0.6b_ace15.safetensors",
      "qwen_1.7b_ace15.safetensors",
      "qwen_4b_ace15.safetensors",
    ],
    ace_step_15_vaes: ["ace_1.5_vae.safetensors"],
    minimax_music_3_missing_nodes: [],
    minimax_music_3_diffusion_models: ["minimax_music3_dit_int8_convrot.safetensors"],
    minimax_music_3_text_encoders: [
      "minimax_music3_text_encoder_pruned_int8_convrot.safetensors",
      "minimax_music3_text_encoder_bf16.safetensors",
    ],
    minimax_music_3_vaes: ["minimax_music3_dav.safetensors"],
  };
}

describe("musicModels helper", () => {
  it("normalizes engines, labels, durations, steps, and DiT CFG defaults", () => {
    assert.equal(normalizeMusicEngine(undefined), "yue2");
    assert.equal(normalizeMusicEngine("unknown"), "yue2");
    assert.equal(normalizeMusicEngine("ace_step_15"), "ace_step_15");
    assert.equal(normalizeMusicEngine("minimax_music_3"), "minimax_music_3");

    assert.equal(musicEngineLabel("yue2"), "YuE2");
    assert.equal(musicEngineLabel("ace_step_15"), "ACE-Step 1.5");
    assert.equal(musicEngineLabel("minimax_music_3"), "MiniMax Music 3");

    assert.equal(engineMaxDuration("yue2"), 360);
    assert.equal(engineMaxDuration("minimax_music_3"), 360);
    assert.equal(engineMaxDuration("ace_step_15"), 1000);

    assert.equal(defaultStepsForEngine("yue2"), 32);
    assert.equal(defaultStepsForEngine("ace_step_15", "acestep_v1.5_turbo.safetensors"), 8);
    assert.equal(defaultStepsForEngine("ace_step_15", "acestep_v1.5_xl_base_bf16.safetensors"), 50);
    assert.equal(defaultStepsForEngine("minimax_music_3"), 30);

    assert.equal(defaultDitCfgForEngine("yue2"), undefined);
    assert.equal(defaultDitCfgForEngine("ace_step_15", "acestep_v1.5_turbo.safetensors"), 1.0);
    assert.equal(defaultDitCfgForEngine("ace_step_15", "acestep_v1.5_xl_base_bf16.safetensors"), 6.0);
    assert.equal(defaultDitCfgForEngine("ace_step_15", "acestep_v1.5_xl_sft_bf16.safetensors"), 7.0);
    assert.equal(defaultDitCfgForEngine("minimax_music_3"), 1.7);
  });

  it("exposes valid SHA-256 hashes and categories for all downloadable music assets", () => {
    const allFiles = [
      YUE2_DOWNLOADS.int8_convrot,
      YUE2_DOWNLOADS.bf16,
      ACE_STEP_15_AIO_FILE,
      ...ACE_STEP_15_SPLIT_TURBO_FILES,
      ACE_STEP_15_4B_ENCODER_FILE,
      ...MINIMAX_MUSIC_3_INT8_FILES,
      MINIMAX_MUSIC_3_FP16_DIT_FILE,
    ];
    for (const file of allFiles) {
      assert.match(file.sha256, /^[0-9a-f]{64}$/);
      assert.ok(file.url.startsWith("https://huggingface.co/Comfy-Org/"));
      assert.ok(["checkpoints", "diffusion_models", "text_encoders", "vae"].includes(file.category));
    }
    assert.equal(ACE_TIME_SIGNATURES.length, 4);
    assert.equal(ACE_KEYSCALES.length, 34);
    assert.equal(ACE_LANGUAGES.length, 51);
  });

  it("picks preferred encoders and validates per-engine readiness", () => {
    const caps = sampleCaps();
    assert.deepEqual(pickPreferredAceEncoders(caps.ace_step_15_text_encoders ?? []), {
      primary: "qwen_0.6b_ace15.safetensors",
      secondary: "qwen_1.7b_ace15.safetensors",
    });
    assert.equal(
      pickPreferredMinimaxEncoder(caps.minimax_music_3_text_encoders ?? []),
      "minimax_music3_text_encoder_pruned_int8_convrot.safetensors",
    );
    assert.deepEqual(aceStepModelOptions(caps), [
      "ace_step_1.5_turbo_aio.safetensors",
      "acestep_v1.5_turbo.safetensors",
    ]);
    assert.equal(isAceStepAioCheckpoint(caps, "ace_step_1.5_turbo_aio.safetensors"), true);
    assert.equal(isAceStepAioCheckpoint(caps, "acestep_v1.5_turbo.safetensors"), false);

    assert.equal(
      isLocalEngineReady("yue2", caps, { checkpoint: "yue2_3b_bf16.safetensors" }),
      true,
    );
    assert.equal(
      isLocalEngineReady("ace_step_15", caps, { checkpoint: "ace_step_1.5_turbo_aio.safetensors" }),
      true,
    );
    assert.equal(
      isLocalEngineReady("ace_step_15", caps, {
        checkpoint: "acestep_v1.5_turbo.safetensors",
        text_encoder: "qwen_0.6b_ace15.safetensors",
        text_encoder_2: "qwen_1.7b_ace15.safetensors",
        vae: "ace_1.5_vae.safetensors",
      }),
      true,
    );
    assert.equal(
      isLocalEngineReady("ace_step_15", caps, {
        checkpoint: "acestep_v1.5_turbo.safetensors",
        text_encoder: "qwen_0.6b_ace15.safetensors",
      }),
      false,
    );
    assert.equal(
      isLocalEngineReady("minimax_music_3", caps, {
        checkpoint: "minimax_music3_dit_int8_convrot.safetensors",
        text_encoder: "minimax_music3_text_encoder_pruned_int8_convrot.safetensors",
        vae: "minimax_music3_dav.safetensors",
      }),
      true,
    );
    assert.equal(
      isLocalEngineReady("minimax_music_3", caps, {
        checkpoint: "minimax_music3_dit_int8_convrot.safetensors",
        text_encoder: "minimax_music3_text_encoder_pruned_int8_convrot.safetensors",
      }),
      false,
    );

    const missing = { ...caps, minimax_music_3_missing_nodes: ["MiniMaxMusic3TextEncode"] };
    assert.deepEqual(engineMissingNodes("minimax_music_3", missing), ["MiniMaxMusic3TextEncode"]);
    assert.equal(
      isLocalEngineReady("minimax_music_3", missing, {
        checkpoint: "minimax_music3_dit_int8_convrot.safetensors",
        text_encoder: "minimax_music3_text_encoder_pruned_int8_convrot.safetensors",
        vae: "minimax_music3_dav.safetensors",
      }),
      false,
    );
  });
});
