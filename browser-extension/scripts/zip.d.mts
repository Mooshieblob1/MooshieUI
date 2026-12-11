export interface ZipEntryInput {
  name: string;
  data: Uint8Array;
  mtime?: Date;
}

export function crc32(data: Uint8Array): number;
export function createZipBuffer(entries: ZipEntryInput[]): Uint8Array;
export function writeDirectoryZip(
  sourceDir: string,
  outZipPath: string,
  options?: { excludeTopDirs?: string[]; prefix?: string },
): { entryCount: number; bytes: number };
