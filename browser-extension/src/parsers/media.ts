import type { ExtensionMediaTarget } from "../shared/types.ts";

const AUDIO_EXTENSIONS = new Set([
  ".mp3",
  ".wav",
  ".flac",
  ".ogg",
  ".opus",
  ".m4a",
  ".aac",
  ".wma",
]);

const VIDEO_EXTENSIONS = new Set([".mp4", ".webm", ".mov", ".m4v", ".mkv", ".avi"]);

const MUSIC_LINK_HOSTS = [
  "suno.com",
  "www.suno.com",
  "app.suno.ai",
  "udio.com",
  "www.udio.com",
  "youtube.com",
  "www.youtube.com",
  "music.youtube.com",
  "m.youtube.com",
  "youtu.be",
  "soundcloud.com",
  "www.soundcloud.com",
  "bandcamp.com",
  "open.spotify.com",
  "spotify.com",
];

export interface MediaClassification {
  mediaKind: "audio" | "video";
  defaultTarget: ExtensionMediaTarget;
  isStreamingLink: boolean;
  filename?: string;
}

function fileExtension(pathname: string): string {
  const leaf = pathname.split("/").pop() ?? "";
  const dot = leaf.lastIndexOf(".");
  if (dot < 0) return "";
  return leaf.slice(dot).toLowerCase();
}

function cleanFilename(pathname: string): string | undefined {
  const leaf = pathname.split("/").pop()?.trim();
  return leaf && leaf.length > 0 ? leaf : undefined;
}

function matchesHost(hostname: string, candidate: string): boolean {
  const host = hostname.toLowerCase();
  const c = candidate.toLowerCase();
  return host === c || host.endsWith(`.${c}`);
}

export function classifyMediaUrl(
  rawUrl: string,
  explicitMediaType?: string,
): MediaClassification | null {
  let parsed: URL;
  try {
    parsed = new URL(rawUrl);
  } catch {
    return null;
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    return null;
  }

  const ext = fileExtension(parsed.pathname);
  const filename = cleanFilename(parsed.pathname);

  if (AUDIO_EXTENSIONS.has(ext)) {
    return {
      mediaKind: "audio",
      defaultTarget: "music_style",
      isStreamingLink: false,
      filename,
    };
  }
  if (VIDEO_EXTENSIONS.has(ext)) {
    return {
      mediaKind: "video",
      defaultTarget: "video_scene",
      isStreamingLink: false,
      filename,
    };
  }
  if (MUSIC_LINK_HOSTS.some((h) => matchesHost(parsed.hostname, h))) {
    return {
      mediaKind: "audio",
      defaultTarget: "music_link",
      isStreamingLink: true,
    };
  }
  if (explicitMediaType === "audio") {
    return {
      mediaKind: "audio",
      defaultTarget: "music_style",
      isStreamingLink: false,
      filename,
    };
  }
  if (explicitMediaType === "video") {
    return {
      mediaKind: "video",
      defaultTarget: "video_scene",
      isStreamingLink: false,
      filename,
    };
  }
  return null;
}
