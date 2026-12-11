import type { BooruSiteKind, BooruTagGroups } from "../shared/types.ts";

export interface BooruSelectOptions {
  includeArtist: boolean;
  includeCharacter: boolean;
  includeCopyright: boolean;
  includeGeneral: boolean;
  includeMeta: boolean;
}

export const DEFAULT_BOORU_OPTIONS: BooruSelectOptions = {
  includeArtist: true,
  includeCharacter: true,
  includeCopyright: true,
  includeGeneral: true,
  includeMeta: false,
};

export function detectBooruSite(rawUrl: string): BooruSiteKind | null {
  try {
    const parsed = new URL(rawUrl);
    const host = parsed.hostname.toLowerCase();
    if (host === "danbooru.donmai.us" || host === "hijiribe.donmai.us" || host === "sonohara.donmai.us") {
      return /^\/posts\/\d+/.test(parsed.pathname) ? "danbooru" : null;
    }
    if (host === "gelbooru.com" || host === "www.gelbooru.com") {
      return parsed.searchParams.get("page") === "post" && parsed.searchParams.get("s") === "view"
        ? "gelbooru"
        : null;
    }
    if (host === "safebooru.org" || host === "www.safebooru.org") {
      return parsed.searchParams.get("page") === "post" && parsed.searchParams.get("s") === "view"
        ? "safebooru"
        : null;
    }
    if (host === "animadex.moe" || host === "www.animadex.moe" || host === "animadex.org") {
      return /\/(post|posts|character|image)/.test(parsed.pathname) ? "animadex" : null;
    }
    return null;
  } catch {
    return null;
  }
}

export function cleanBooruTag(raw: string): string {
  return raw.replace(/_/g, " ").replace(/\s+/g, " ").trim();
}

export function selectBooruTags(
  groups: BooruTagGroups,
  options: BooruSelectOptions = DEFAULT_BOORU_OPTIONS,
): string[] {
  const ordered: string[] = [];
  if (options.includeArtist) ordered.push(...groups.artist);
  if (options.includeCharacter) ordered.push(...groups.character);
  if (options.includeCopyright) ordered.push(...groups.copyright);
  if (options.includeGeneral) ordered.push(...groups.general);
  if (options.includeMeta) ordered.push(...groups.meta);

  const seen = new Set<string>();
  const out: string[] = [];
  for (const tag of ordered) {
    const cleaned = cleanBooruTag(tag);
    if (!cleaned) continue;
    const key = cleaned.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(cleaned);
  }
  return out;
}

function collectTexts(root: ParentNode, selectors: string[]): string[] {
  const results: string[] = [];
  for (const selector of selectors) {
    const nodes = root.querySelectorAll(selector);
    if (nodes.length > 0) {
      nodes.forEach((el) => {
        const attrTag = el.getAttribute("data-tag-name") ?? el.getAttribute("data-tag");
        const raw = attrTag || el.textContent || "";
        const cleaned = cleanBooruTag(raw);
        if (cleaned) results.push(cleaned);
      });
      if (results.length > 0) return results;
    }
  }
  return results;
}

/** Scrape grouped tags from a live booru post DOM document. */
export function scrapeBooruDom(doc: Document, site: BooruSiteKind): BooruTagGroups {
  if (site === "danbooru") {
    return {
      artist: collectTexts(doc, [
        "#tag-list .artist-tag-list li[data-tag-name]",
        ".tag-type-1 a.search-tag",
      ]),
      character: collectTexts(doc, [
        "#tag-list .character-tag-list li[data-tag-name]",
        ".tag-type-4 a.search-tag",
      ]),
      copyright: collectTexts(doc, [
        "#tag-list .copyright-tag-list li[data-tag-name]",
        ".tag-type-3 a.search-tag",
      ]),
      general: collectTexts(doc, [
        "#tag-list .general-tag-list li[data-tag-name]",
        ".tag-type-0 a.search-tag",
      ]),
      meta: collectTexts(doc, [
        "#tag-list .meta-tag-list li[data-tag-name]",
        ".tag-type-5 a.search-tag",
      ]),
    };
  }

  if (site === "gelbooru" || site === "safebooru") {
    return {
      artist: collectTexts(doc, ["#tag-list li.tag-type-artist a:last-of-type", ".tag-type-artist a"]),
      character: collectTexts(doc, ["#tag-list li.tag-type-character a:last-of-type", ".tag-type-character a"]),
      copyright: collectTexts(doc, ["#tag-list li.tag-type-copyright a:last-of-type", ".tag-type-copyright a"]),
      general: collectTexts(doc, ["#tag-list li.tag-type-general a:last-of-type", ".tag-type-general a"]),
      meta: collectTexts(doc, ["#tag-list li.tag-type-metadata a:last-of-type", ".tag-type-metadata a"]),
    };
  }

  // Animadex: scan tagged chips/links or structured tag sections if present.
  return {
    artist: collectTexts(doc, ["[data-tag-category='artist']", "[data-category='artist']"]),
    character: collectTexts(doc, ["[data-tag-category='character']", "[data-category='character']"]),
    copyright: collectTexts(doc, ["[data-tag-category='copyright']", "[data-category='copyright']"]),
    general: collectTexts(doc, [
      "[data-tag-category='general']",
      "[data-category='general']",
      "[data-tag-name]",
    ]),
    meta: collectTexts(doc, ["[data-tag-category='meta']", "[data-category='meta']"]),
  };
}
