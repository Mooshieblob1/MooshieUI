import assert from "node:assert/strict";
import test from "node:test";
import {
  buildH3Context,
  h3ManualTemplate,
  h3RewriteSystemPrompt,
  validateH3Response,
} from "../../src/lib/utils/h3Prompt.ts";

function makeRefResponse({
  subjects = "<Subject 1> is the woman in <Picture 1>.",
  summary = "[reference generation] The target video shows <Subject 1> walking.",
  retention = "<Subject 1> (appears in [Shot 1]): fully_preserved - face and clothes.",
  detailed = "The target video is in a cinematic style.\n[Shot 1] <Subject 1> walks forward.",
} = {}): string {
  return `subject_definitions:
${subjects}

summary:
${summary}

retention_analysis:
${retention}

detailed_description:
${detailed}

overall_soundscape:
Light footsteps on pavement.

non_diegetic_music:
N/A`;
}

test("refSystemPrompt describes images-only, images+videos, and audio toggle accurately", () => {
  const imagesOnly = h3RewriteSystemPrompt(
    buildH3Context({
      variant: "ref2va",
      frames: 124,
      hasFirstFrame: false,
      hasLastFrame: false,
      referenceImageCount: 1,
    }),
  );
  assert.ok(imagesOnly.includes("1 reference image is attached"));
  assert.ok(imagesOnly.includes("do not invent <Video N> or <Audio N> labels"));

  const withVideoAndAudio = h3RewriteSystemPrompt(
    buildH3Context({
      variant: "ref2va",
      frames: 124,
      hasFirstFrame: false,
      hasLastFrame: false,
      referenceImageCount: 1,
      referenceVideoCount: 1,
      referenceVideoAudioEnabled: true,
    }),
  );
  assert.ok(withVideoAndAudio.includes("1 reference image is attached"));
  assert.ok(withVideoAndAudio.includes("1 reference video is attached"));
  assert.ok(withVideoAndAudio.includes("<Audio 1>"));

  const withVideoNoAudio = h3RewriteSystemPrompt(
    buildH3Context({
      variant: "ref2va",
      frames: 124,
      hasFirstFrame: false,
      hasLastFrame: false,
      referenceImageCount: 0,
      referenceVideoCount: 2,
      referenceVideoAudioEnabled: false,
    }),
  );
  assert.ok(withVideoNoAudio.includes("There are no reference images attached"));
  assert.ok(withVideoNoAudio.includes("<Video 1> through <Video 2>"));
  assert.ok(withVideoNoAudio.includes("There is no reference audio attached"));
});

test("validateH3Response validates Picture and Video label bounds in ref2va", () => {
  const imagesPlusOneVideo = buildH3Context({
    variant: "ref2va",
    frames: 124,
    hasFirstFrame: false,
    hasLastFrame: false,
    referenceImageCount: 1,
    referenceVideoCount: 1,
  });

  const valid = makeRefResponse({
    subjects: "<Subject 1> is the woman in <Picture 1>.\n<Video 1> is the guide clip.",
    summary: "[reference generation + video editing] Replace the person in <Video 1> with <Subject 1>.",
    retention:
      "<Subject 1> (appears in [Shot 1]): fully_preserved - face and outfit.\n<Video 1> (appears in [Shot 1]): partially_preserved - motion and framing.",
    detailed:
      "The target video is in a live-action style.\n[Shot 1] Following <Video 1>, <Subject 1> steps forward.",
  });
  assert.deepEqual(validateH3Response(valid, imagesPlusOneVideo), { ok: true, rule: null });

  const badVideo = makeRefResponse({
    subjects: "<Subject 1> is in <Picture 1>.\n<Video 2> is extra.",
  });
  assert.equal(validateH3Response(badVideo, imagesPlusOneVideo).ok, false);

  const videosOnly = buildH3Context({
    variant: "ref2va",
    frames: 124,
    hasFirstFrame: false,
    hasLastFrame: false,
    referenceImageCount: 0,
    referenceVideoCount: 1,
  });
  const unexpectedPicture = makeRefResponse({
    subjects: "<Subject 1> is the woman in <Picture 1>.",
  });
  assert.equal(validateH3Response(unexpectedPicture, videosOnly).ok, false);

  const validVideoOnly = makeRefResponse({
    subjects: "<Video 1> is the reference clip.",
    summary: "[video editing] Restyle <Video 1> into watercolor.",
    retention: "<Video 1> (appears in [Shot 1]): partially_preserved - camera and motion.",
    detailed: "The target video is in a watercolor style.\n[Shot 1] The scene from <Video 1> plays out.",
  });
  assert.deepEqual(validateH3Response(validVideoOnly, videosOnly), { ok: true, rule: null });
});

test("h3ManualTemplate adapts subject_definitions and retention_analysis for reference videos", () => {
  const mixed = h3ManualTemplate(
    buildH3Context({
      variant: "ref2va",
      frames: 124,
      hasFirstFrame: false,
      hasLastFrame: false,
      referenceImageCount: 1,
      referenceVideoCount: 1,
    }),
  );
  assert.ok(mixed.includes("<Picture 1>"));
  assert.ok(mixed.includes("<Video 1>"));
  assert.ok(mixed.includes("[reference generation + video editing]"));

  const videoOnly = h3ManualTemplate(
    buildH3Context({
      variant: "ref2va",
      frames: 124,
      hasFirstFrame: false,
      hasLastFrame: false,
      referenceImageCount: 0,
      referenceVideoCount: 1,
    }),
  );
  assert.ok(!videoOnly.includes("<Picture 1>"));
  assert.ok(videoOnly.includes("<Video 1>"));
  assert.ok(videoOnly.includes("[video editing]"));
});
