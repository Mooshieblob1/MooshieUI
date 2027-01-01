export interface BgRemovalModelSpec {
  part: "background";
  filename: string;
  category: "background_removal";
  url: string;
  sizeBytes: number;
  sha256: string;
}

const COMFY_BIREFNET_BASE =
  "https://huggingface.co/Comfy-Org/BiRefNet/resolve/884af709e9b795d89dafbf97f29c8d6a2386f5c6";

export const BIREFNET_MODEL_SPEC: BgRemovalModelSpec = {
  part: "background",
  filename: "birefnet.safetensors",
  category: "background_removal",
  url: `${COMFY_BIREFNET_BASE}/background_removal/birefnet.safetensors`,
  sizeBytes: 444_473_596,
  sha256: "9ab37426bf4de0567af6b5d21b16151357149139362e6e8992021b8ce356a154",
};

export function hasBgRemovalModel(models: string[] | undefined | null): boolean {
  return Array.isArray(models) && models.length > 0;
}
