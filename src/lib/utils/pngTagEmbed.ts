const crcTable = new Uint32Array(256);
for (let n = 0; n < 256; n++) {
  let c = n;
  for (let k = 0; k < 8; k++) {
    c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  }
  crcTable[n] = c;
}

function crc32(buf: Uint8Array): number {
  let crc = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    crc = crcTable[(crc ^ buf[i]) & 0xff] ^ (crc >>> 8);
  }
  return (crc ^ 0xffffffff) >>> 0;
}

function createChunk(type: string, data: Uint8Array): Uint8Array {
  const length = data.length;
  const buffer = new Uint8Array(4 + 4 + length + 4);
  const view = new DataView(buffer.buffer);
  view.setUint32(0, length, false);
  for (let i = 0; i < 4; i++) {
    buffer[4 + i] = type.charCodeAt(i);
  }
  buffer.set(data, 8);
  const crc = crc32(buffer.subarray(4, 4 + 4 + length));
  view.setUint32(8 + length, crc, false);
  return buffer;
}

function createTextChunk(keyword: string, text: string): Uint8Array {
  const encoder = new TextEncoder();
  const keyBytes = encoder.encode(keyword);
  const valBytes = encoder.encode(text);
  const data = new Uint8Array(keyBytes.length + 1 + valBytes.length);
  data.set(keyBytes, 0);
  data[keyBytes.length] = 0;
  data.set(valBytes, keyBytes.length + 1);
  return createChunk("tEXt", data);
}

function blobToPng(blob: Blob): Promise<Blob> {
  return new Promise((resolve, reject) => {
    const objectUrl = URL.createObjectURL(blob);
    const img = new Image();
    img.onload = () => {
      try {
        URL.revokeObjectURL(objectUrl);
        let width = img.width;
        let height = img.height;
        const targetPixels = 1024 * 1024;
        const currentPixels = width * height;
        if (currentPixels > targetPixels) {
          const scale = Math.sqrt(targetPixels / currentPixels);
          width = Math.max(1, Math.round(width * scale));
          height = Math.max(1, Math.round(height * scale));
        }
        const canvas = document.createElement("canvas");
        canvas.width = width;
        canvas.height = height;
        const ctx = canvas.getContext("2d");
        if (!ctx) {
          reject(new Error("Could not create canvas context"));
          return;
        }
        ctx.imageSmoothingEnabled = true;
        ctx.imageSmoothingQuality = "high";
        ctx.drawImage(img, 0, 0, width, height);
        canvas.toBlob((out) => {
          if (out) resolve(out);
          else reject(new Error("Failed to encode PNG"));
        }, "image/png");
      } catch (err) {
        reject(err);
      }
    };
    img.onerror = () => {
      URL.revokeObjectURL(objectUrl);
      reject(new Error("Failed to decode image"));
    };
    img.src = objectUrl;
  });
}

/**
 * Re-encode an image blob as PNG (~1 MP cap) and inject NovelAI-compatible
 * prompt metadata chunks (`Software`, `Source`, `Description`, `Comment`).
 */
export async function embedTagsInPngBlob(sourceBlob: Blob, prompt: string): Promise<Blob> {
  const pngBlob = await blobToPng(sourceBlob);
  const arrayBuffer = await pngBlob.arrayBuffer();
  const data = new Uint8Array(arrayBuffer);
  const signature = [137, 80, 78, 71, 13, 10, 26, 10];
  for (let i = 0; i < 8; i++) {
    if (data[i] !== signature[i]) {
      throw new Error("Invalid PNG header");
    }
  }

  const metadataChunks = [
    createTextChunk("Software", "NovelAI"),
    createTextChunk("Source", "NovelAI"),
    createTextChunk("Description", prompt),
    createTextChunk("Comment", JSON.stringify({ prompt })),
  ];

  const chunks: Uint8Array[] = [data.subarray(0, 8)];
  const view = new DataView(arrayBuffer);
  let offset = 8;
  while (offset < data.length) {
    const length = view.getUint32(offset, false);
    const type = String.fromCharCode(
      data[offset + 4],
      data[offset + 5],
      data[offset + 6],
      data[offset + 7],
    );
    const total = length + 12;
    chunks.push(data.subarray(offset, offset + total));
    offset += total;
    if (type === "IHDR") {
      chunks.push(...metadataChunks);
    }
  }

  const totalLength = chunks.reduce((acc, chunk) => acc + chunk.length, 0);
  const merged = new Uint8Array(totalLength);
  let cursor = 0;
  for (const chunk of chunks) {
    merged.set(chunk, cursor);
    cursor += chunk.length;
  }
  return new Blob([merged], { type: "image/png" });
}
