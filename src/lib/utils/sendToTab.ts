export type SendToTabMode = "img2img" | "inpainting" | "outpainting";

export interface TabTarget {
  id: string;
  /** 1-based tab position in the strip, matching the UI badge. */
  index: number;
  name: string;
  prompt: string;
  mode: SendToTabMode;
}

/**
 * Pick the destination generation mode when routing an image to another tab.
 * Inpainting and outpainting tabs keep their image workflow; any other mode
 * (txt2img, img2img, image_edit, video) switches to img2img.
 */
export function targetModeForTab(tabMode: string): SendToTabMode {
  if (tabMode === "inpainting" || tabMode === "outpainting") return tabMode;
  return "img2img";
}

/** Collect every strip tab except the currently active one, keeping strip numbering. */
export function listOtherTabTargets<T extends { id: string }>(
  stripTabs: readonly T[],
  activeId: string,
  describe: (tab: T) => { name: string; prompt: string; mode: string },
): TabTarget[] {
  const targets: TabTarget[] = [];
  for (let i = 0; i < stripTabs.length; i++) {
    const tab = stripTabs[i]!;
    if (tab.id === activeId) continue;
    const info = describe(tab);
    targets.push({
      id: tab.id,
      index: i + 1,
      name: info.name,
      prompt: info.prompt,
      mode: targetModeForTab(info.mode),
    });
  }
  return targets;
}

/** Short human-readable label for a tab menu item or toast. */
export function formatTabTargetLabel(
  target: Pick<TabTarget, "index" | "name" | "prompt">,
  emptyPromptLabel: string,
  maxPromptChars = 28,
): string {
  const rawName = target.name.trim();
  if (rawName) return `${target.index}. ${rawName}`;
  const cleanPrompt = target.prompt.replace(/\s+/g, " ").trim();
  if (!cleanPrompt) return `${target.index}. ${emptyPromptLabel}`;
  const limit = Math.max(4, maxPromptChars);
  const short = cleanPrompt.length > limit ? `${cleanPrompt.slice(0, limit - 3).trimEnd()}...` : cleanPrompt;
  return `${target.index}. ${short}`;
}
