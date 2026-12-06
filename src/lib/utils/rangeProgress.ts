/**
 * Syncs `--range-progress` (0%..100%) on every `<input type="range">` so WebKit
 * slider tracks can paint a filled left accent rail without per-component wiring.
 */

export function computeRangePercent(value: number, min: number, max: number): number {
  const safeMin = Number.isFinite(min) ? min : 0;
  const safeMax = Number.isFinite(max) ? max : 100;
  if (safeMax <= safeMin) return 0;
  const safeVal = Number.isFinite(value) ? value : safeMin;
  const raw = ((safeVal - safeMin) / (safeMax - safeMin)) * 100;
  return Math.max(0, Math.min(100, raw));
}

export function syncRangeInput(el: HTMLInputElement): void {
  if (el.type !== "range") return;
  const min = el.min === "" ? 0 : Number(el.min);
  const max = el.max === "" ? 100 : Number(el.max);
  const val = el.value === "" ? (Number.isFinite(min) ? min : 0) : Number(el.value);
  const pct = computeRangePercent(val, min, max);
  el.style.setProperty("--range-progress", `${pct.toFixed(2)}%`);
}

let prototypePatched = false;

function patchRangePropertySetters(): void {
  if (prototypePatched || typeof HTMLInputElement === "undefined") return;
  prototypePatched = true;
  for (const prop of ["value", "min", "max"] as const) {
    const desc = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, prop);
    if (!desc?.set || !desc?.get || !desc.configurable) continue;
    const origGet = desc.get;
    const origSet = desc.set;
    Object.defineProperty(HTMLInputElement.prototype, prop, {
      configurable: true,
      enumerable: desc.enumerable ?? true,
      get() {
        return origGet.call(this);
      },
      set(next: string) {
        origSet.call(this, next);
        if ((this as HTMLInputElement).type === "range") {
          syncRangeInput(this as HTMLInputElement);
        }
      },
    });
  }
}

export function installRangeProgressSync(): () => void {
  if (typeof document === "undefined") return () => {};

  patchRangePropertySetters();

  const syncAllIn = (root: ParentNode) => {
    const inputs = root.querySelectorAll?.('input[type="range"]');
    if (!inputs) return;
    inputs.forEach((node) => {
      if (node instanceof HTMLInputElement) syncRangeInput(node);
    });
  };

  syncAllIn(document);

  const onRangeEvent = (e: Event) => {
    const target = e.target;
    if (target instanceof HTMLInputElement && target.type === "range") {
      syncRangeInput(target);
    }
  };

  document.addEventListener("input", onRangeEvent, true);
  document.addEventListener("change", onRangeEvent, true);

  const observer =
    typeof MutationObserver !== "undefined" && document.body
      ? new MutationObserver((mutations) => {
          for (const m of mutations) {
            if (m.type === "attributes") {
              if (m.target instanceof HTMLInputElement && m.target.type === "range") {
                syncRangeInput(m.target);
              }
              continue;
            }
            for (const added of m.addedNodes) {
              if (added instanceof HTMLInputElement) {
                if (added.type === "range") syncRangeInput(added);
              } else if (added instanceof Element) {
                syncAllIn(added);
              }
            }
          }
        })
      : null;

  if (observer && document.body) {
    observer.observe(document.body, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ["min", "max", "value", "type"],
    });
  }

  return () => {
    document.removeEventListener("input", onRangeEvent, true);
    document.removeEventListener("change", onRangeEvent, true);
    observer?.disconnect();
  };
}
