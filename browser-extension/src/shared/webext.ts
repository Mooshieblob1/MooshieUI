/**
 * Strongly typed cross-browser WebExtension API wrapper covering Chromium
 * callback APIs and Firefox promise APIs without leaking `any`.
 */

export interface WebExtTab {
  id?: number;
  url?: string;
  title?: string;
  windowId?: number;
  active?: boolean;
}

export interface ContextMenuCreateProps {
  id: string;
  title?: string;
  parentId?: string;
  contexts?: string[];
  targetUrlPatterns?: string[];
  type?: "normal" | "checkbox" | "radio" | "separator";
}

export interface ContextMenuClickInfo {
  menuItemId: string | number;
  parentMenuItemId?: string | number;
  mediaType?: string;
  srcUrl?: string;
  linkUrl?: string;
  selectionText?: string;
  pageUrl?: string;
}

export interface MessageSender {
  tab?: WebExtTab;
  url?: string;
  id?: string;
}

interface RawBrowserNamespace {
  runtime?: {
    id?: string;
    lastError?: { message?: string };
    getURL: (path: string) => string;
    sendMessage: (message: unknown, cb?: (resp: unknown) => void) => Promise<unknown> | void;
    onMessage: {
      addListener: (
        fn: (
          message: unknown,
          sender: MessageSender,
          sendResponse: (resp?: unknown) => void,
        ) => boolean | Promise<unknown> | void,
      ) => void;
    };
    onInstalled: { addListener: (fn: () => void) => void };
    onStartup: { addListener: (fn: () => void) => void };
  };
  storage?: {
    local: {
      get: (
        keys: string | string[] | null,
        cb?: (items: Record<string, unknown>) => void,
      ) => Promise<Record<string, unknown>> | void;
      set: (items: Record<string, unknown>, cb?: () => void) => Promise<void> | void;
    };
  };
  tabs?: {
    query: (queryInfo: { active?: boolean; currentWindow?: boolean }, cb?: (tabs: WebExtTab[]) => void) => Promise<WebExtTab[]> | void;
    sendMessage: (tabId: number, message: unknown, cb?: (resp: unknown) => void) => Promise<unknown> | void;
    create: (props: { url: string }, cb?: (tab: WebExtTab) => void) => Promise<WebExtTab> | void;
    captureVisibleTab: (
      windowId: number | undefined,
      options: { format: "png" | "jpeg" },
      cb?: (dataUrl: string) => void,
    ) => Promise<string> | void;
  };
  contextMenus?: {
    removeAll: (cb?: () => void) => Promise<void> | void;
    create: (props: ContextMenuCreateProps, cb?: () => void) => number | string;
    onClicked: { addListener: (fn: (info: ContextMenuClickInfo, tab?: WebExtTab) => void) => void };
  };
  action?: {
    setBadgeText: (details: { text: string }) => Promise<void> | void;
    setBadgeBackgroundColor: (details: { color: string }) => Promise<void> | void;
    setTitle: (details: { title: string }) => Promise<void> | void;
  };
  alarms?: {
    create: (name: string, alarmInfo: { periodInMinutes: number }) => void;
    onAlarm: { addListener: (fn: (alarm: { name: string }) => void) => void };
  };
  commands?: {
    onCommand: { addListener: (fn: (command: string, tab?: WebExtTab) => void) => void };
  };
  notifications?: {
    create: (
      id: string,
      options: { type: "basic"; iconUrl: string; title: string; message: string },
      cb?: (notificationId: string) => void,
    ) => Promise<string> | void;
  };
  offscreen?: {
    createDocument: (params: {
      url: string;
      reasons: string[];
      justification: string;
    }) => Promise<void>;
    closeDocument?: () => Promise<void>;
  };
}

function rawApi(): RawBrowserNamespace {
  const g = globalThis as unknown as {
    browser?: RawBrowserNamespace;
    chrome?: RawBrowserNamespace;
  };
  if (g.browser?.runtime) return g.browser;
  if (g.chrome?.runtime) return g.chrome;
  throw new Error("WebExtension runtime API unavailable");
}

function hasPromiseBrowser(): boolean {
  const g = globalThis as unknown as { browser?: RawBrowserNamespace };
  return !!g.browser?.runtime;
}

function callAsync<T>(
  invokePromise: () => Promise<T> | void,
  invokeCallback: (cb: (result: T) => void) => Promise<T> | void,
): Promise<T> {
  if (hasPromiseBrowser()) {
    return Promise.resolve(invokePromise() as Promise<T>);
  }
  return new Promise<T>((resolve, reject) => {
    let settled = false;
    const finishResolve = (result: T) => {
      if (settled) return;
      settled = true;
      resolve(result);
    };
    const finishReject = (err: unknown) => {
      if (settled) return;
      settled = true;
      reject(err instanceof Error ? err : new Error(String(err)));
    };
    const maybePromise = invokeCallback((result: T) => {
      const err = rawApi().runtime?.lastError;
      if (err) {
        finishReject(new Error(err.message || "Extension API error"));
      } else {
        finishResolve(result);
      }
    });
    if (maybePromise && typeof (maybePromise as Promise<T>).then === "function") {
      maybePromise.then(finishResolve, finishReject);
    }
  });
}

export const ext = {
  runtime: {
    getURL(path: string): string {
      return rawApi().runtime!.getURL(path);
    },
    sendMessage<T = unknown>(message: unknown): Promise<T> {
      return callAsync<T>(
        () => rawApi().runtime!.sendMessage(message) as Promise<T> | void,
        (cb) => rawApi().runtime!.sendMessage(message, cb as (r: unknown) => void) as Promise<T> | void,
      );
    },
    onInstalled(fn: () => void): void {
      rawApi().runtime!.onInstalled.addListener(fn);
    },
    onStartup(fn: () => void): void {
      rawApi().runtime!.onStartup.addListener(fn);
    },
    onMessage(
      handler: (
        message: unknown,
        sender: MessageSender,
      ) => Promise<unknown> | unknown,
    ): void {
      rawApi().runtime!.onMessage.addListener((message, sender, sendResponse) => {
        const result = handler(message, sender);
        if (result === undefined) {
          return false;
        }
        if (result && typeof (result as Promise<unknown>).then === "function") {
          if (hasPromiseBrowser()) {
            return result as Promise<unknown>;
          }
          (result as Promise<unknown>).then(
            (val) => {
              if (val !== undefined) sendResponse(val);
            },
            (err) => sendResponse({ ok: false, error: err instanceof Error ? err.message : String(err) }),
          );
          return true;
        }
        sendResponse(result);
        return false;
      });
    },
  },

  storage: {
    get(keys: string | string[] | null): Promise<Record<string, unknown>> {
      return callAsync<Record<string, unknown>>(
        () => rawApi().storage!.local.get(keys),
        (cb) => rawApi().storage!.local.get(keys, cb),
      );
    },
    set(items: Record<string, unknown>): Promise<void> {
      return callAsync<void>(
        () => rawApi().storage!.local.set(items),
        (cb) => rawApi().storage!.local.set(items, cb),
      );
    },
  },

  tabs: {
    queryActive(): Promise<WebExtTab[]> {
      return callAsync<WebExtTab[]>(
        () => rawApi().tabs!.query({ active: true, currentWindow: true }),
        (cb) => rawApi().tabs!.query({ active: true, currentWindow: true }, cb),
      );
    },
    sendMessage<T = unknown>(tabId: number, message: unknown): Promise<T> {
      return callAsync<T>(
        () => rawApi().tabs!.sendMessage(tabId, message) as Promise<T> | void,
        (cb) =>
          rawApi().tabs!.sendMessage(tabId, message, cb as (r: unknown) => void) as Promise<T> | void,
      );
    },
    create(url: string): Promise<WebExtTab> {
      return callAsync<WebExtTab>(
        () => rawApi().tabs!.create({ url }),
        (cb) => rawApi().tabs!.create({ url }, cb),
      );
    },
    captureVisibleTab(windowId?: number): Promise<string> {
      return callAsync<string>(
        () => rawApi().tabs!.captureVisibleTab(windowId, { format: "png" }),
        (cb) => rawApi().tabs!.captureVisibleTab(windowId, { format: "png" }, cb),
      );
    },
  },

  contextMenus: {
    async resetAndBuild(build: (create: (props: ContextMenuCreateProps) => void) => void): Promise<void> {
      const api = rawApi().contextMenus;
      if (!api) return;
      await callAsync<void>(
        () => api.removeAll(),
        (cb) => api.removeAll(cb),
      );
      build((props) => {
        api.create(props);
      });
    },
    onClicked(fn: (info: ContextMenuClickInfo, tab?: WebExtTab) => void): void {
      rawApi().contextMenus?.onClicked.addListener(fn);
    },
  },

  action: {
    setBadge(text: string, color = "#6366f1"): void {
      const api = rawApi().action;
      if (!api) return;
      void api.setBadgeText({ text });
      if (text) void api.setBadgeBackgroundColor({ color });
    },
    setTitle(title: string): void {
      void rawApi().action?.setTitle({ title });
    },
  },

  alarms: {
    createPeriodic(name: string, periodInMinutes: number): void {
      rawApi().alarms?.create(name, { periodInMinutes });
    },
    onAlarm(fn: (alarm: { name: string }) => void): void {
      rawApi().alarms?.onAlarm.addListener(fn);
    },
  },

  commands: {
    onCommand(fn: (command: string, tab?: WebExtTab) => void): void {
      rawApi().commands?.onCommand.addListener(fn);
    },
  },

  notifications: {
    notify(title: string, message: string): void {
      const api = rawApi().notifications;
      if (!api) return;
      try {
        void api.create("", {
          type: "basic",
          iconUrl: rawApi().runtime!.getURL("icons/48.png"),
          title,
          message,
        });
      } catch {
        // Ignore OS notification errors.
      }
    },
  },

  offscreen: {
    isSupported(): boolean {
      const g = globalThis as unknown as { chrome?: RawBrowserNamespace; browser?: RawBrowserNamespace };
      return Boolean((g.browser ?? g.chrome)?.offscreen);
    },
    async ensureDocument(urlPath: string, justification: string): Promise<void> {
      const offscreen = rawApi().offscreen;
      if (!offscreen) {
        throw new Error("Offscreen API unavailable");
      }
      const docUrl = rawApi().runtime!.getURL(urlPath);
      const rt = rawApi().runtime as unknown as {
        getContexts?: (filter: {
          contextTypes?: string[];
          documentUrls?: string[];
        }) => Promise<unknown[]>;
      };
      if (rt.getContexts) {
        const existing = await rt.getContexts({
          contextTypes: ["OFFSCREEN_DOCUMENT"],
          documentUrls: [docUrl],
        });
        if (existing.length > 0) return;
      }
      try {
        await offscreen.createDocument({
          url: urlPath,
          reasons: ["DOM_PARSER", "WORKERS"],
          justification,
        });
      } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        if (!msg.toLowerCase().includes("single offscreen document")) {
          throw err;
        }
      }
    },
  },
};
