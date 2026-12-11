import { DEFAULT_SETTINGS } from "../shared/storage.ts";
import type { BgMessage, ContentMessage, ExtensionSettings } from "../shared/types.ts";
import { ext } from "../shared/webext.ts";
import { BadgeController } from "./badges.ts";
import { DragDockController } from "./dock.ts";
import { findVisibleImageAtPoint } from "./imageHitTest.ts";
import { BooruBarController } from "./sites/booruBar.ts";
import { ModelSitesController } from "./sites/modelSites.ts";
import { openRegionSnip } from "./snip.ts";
import {
  showGalleryMatchToast,
  showTagResultToast,
  showToast,
  showTrustMarkResultToast,
} from "./toast.ts";

let badgeCtrl: BadgeController | null = null;
let modelSitesCtrl: ModelSitesController | null = null;
let booruCtrl: BooruBarController | null = null;
let dragDockCtrl: DragDockController | null = null;
let lastContextImage: { url: string; at: number } | null = null;

document.addEventListener(
  "contextmenu",
  (e) => {
    const url = findVisibleImageAtPoint(e.clientX, e.clientY);
    lastContextImage = url ? { url, at: Date.now() } : null;
  },
  true,
);

async function bootstrap(): Promise<void> {
  let settings: ExtensionSettings = DEFAULT_SETTINGS;
  try {
    const resp = (await ext.runtime.sendMessage({ type: "GET_SETTINGS" } satisfies BgMessage)) as {
      ok?: boolean;
      settings?: ExtensionSettings;
    };
    if (resp?.settings) settings = resp.settings;
  } catch {
    // Use defaults if background isn't awake yet.
  }

  badgeCtrl = new BadgeController(settings);
  modelSitesCtrl = new ModelSitesController(settings);
  booruCtrl = new BooruBarController(settings);
  dragDockCtrl = new DragDockController(settings);

  badgeCtrl.start();
  modelSitesCtrl.start();
  booruCtrl.start();
  dragDockCtrl.start();
}

ext.runtime.onMessage((rawMsg) => {
  const msg = rawMsg as ContentMessage;
  if (!msg || typeof msg.type !== "string") return { ok: false };

  switch (msg.type) {
    case "SETTINGS_UPDATED": {
      badgeCtrl?.updateSettings(msg.settings);
      modelSitesCtrl?.updateSettings(msg.settings);
      booruCtrl?.updateSettings(msg.settings);
      dragDockCtrl?.updateSettings(msg.settings);
      return { ok: true };
    }
    case "SHOW_TOAST": {
      showToast(msg.level, msg.title, msg.detail);
      return { ok: true };
    }
    case "SHOW_TAG_RESULT": {
      showTagResultToast(msg);
      return { ok: true };
    }
    case "SHOW_GALLERY_MATCH": {
      showGalleryMatchToast(msg);
      return { ok: true };
    }
    case "SHOW_TRUSTMARK_RESULT": {
      showTrustMarkResultToast(msg);
      return { ok: true };
    }
    case "OPEN_REGION_SNIP": {
      openRegionSnip(msg.screenshotDataUrl);
      return { ok: true };
    }
    case "GET_LAST_CONTEXT_IMAGE": {
      const fresh =
        lastContextImage && Date.now() - lastContextImage.at <= 5000 ? lastContextImage.url : null;
      return { url: fresh };
    }
  }
});

void bootstrap();
