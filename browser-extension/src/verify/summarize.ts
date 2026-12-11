import type { ImageInspectResult, RecipeSummary } from "../shared/types.ts";
import type { VerificationReport } from "./index.ts";

export function detectMooshieSignal(report: VerificationReport): boolean {
  if (report.parsed.mooshieMarker !== null) return true;
  if (report.iptc.mooshieParametersRaw !== null) return true;
  const creator = (report.iptc.creatorTool ?? "").toLowerCase();
  if (creator.includes("mooshieui")) return true;
  const tool = (report.parsed.recipe?.tool ?? "").toLowerCase();
  if (tool.includes("mooshieui")) return true;
  return false;
}

function asStr(v: unknown): string | null {
  return typeof v === "string" && v.trim() ? v.trim() : null;
}

export function summarizeReport(url: string, report: VerificationReport): ImageInspectResult {
  const isMooshieUi = detectMooshieSignal(report);
  const rec = report.parsed.recipe;
  const hasRecipe = rec !== null;
  const isAi = isMooshieUi || report.hasAnyAiSignal;

  const recipeSummary: RecipeSummary | null = rec
    ? {
        tool: rec.tool,
        mooshieVersion: rec.mooshieVersion,
        mooshieSource: rec.mooshieSource,
        backend: rec.backend,
        positivePrompt: rec.positivePrompt,
        negativePrompt: rec.negativePrompt,
        model: rec.model,
        loras: rec.loras,
        seed: rec.seed,
        steps: rec.steps,
        cfg: rec.cfg,
        sampler: rec.sampler,
        scheduler: rec.scheduler,
        size: rec.size,
      }
    : null;

  let badgeLabel: string | null = null;
  if (isMooshieUi) {
    badgeLabel = report.stealth.found && !hasRecipe ? "MooshieUI Stealth" : "MooshieUI";
  } else if (hasRecipe) {
    badgeLabel = rec.tool.includes("NovelAI")
      ? "NovelAI"
      : rec.tool.includes("ComfyUI")
        ? "ComfyUI"
        : rec.tool.includes("SwarmUI")
          ? "SwarmUI"
          : rec.tool.includes("A1111")
            ? "A1111"
            : "AI Recipe";
  } else if (report.iptc.isAiDisclosed || report.container.c2paPresent) {
    badgeLabel = "AI Media";
  }

  return {
    url,
    format: report.format,
    dimensions: report.container.dimensions,
    isMooshieUi,
    isAi,
    badgeLabel,
    carrier: report.parsed.carrier,
    recoveredFromStealthOnly: report.parsed.recoveredFromStealthOnly,
    iptcDisclosed: report.iptc.isAiDisclosed,
    iptcSourceType: report.iptc.sourceTypeLabel,
    c2paPresent: report.container.c2paPresent,
    stealthFound: report.stealth.found,
    mooshieVersion: asStr(report.parsed.mooshieMarker?.version) ?? rec?.mooshieVersion ?? null,
    mooshieSource: asStr(report.parsed.mooshieMarker?.source) ?? rec?.mooshieSource ?? null,
    recipe: recipeSummary,
  };
}
