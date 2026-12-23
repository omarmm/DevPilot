/** Longest edge sent to a model. Larger screenshots mostly cost time, not accuracy. */
export const MAX_EDGE = 1024;

export interface PreparedImage {
  /** JPEG data URL, for the preview. */
  url: string;
  width: number;
  height: number;
  originalWidth: number;
  originalHeight: number;
}

export function scaledSize(width: number, height: number, max = MAX_EDGE): [number, number] {
  const scale = Math.min(1, max / Math.max(width, height));
  return [Math.max(1, Math.round(width * scale)), Math.max(1, Math.round(height * scale))];
}

/** Decode, scale down and re-encode as JPEG, which also drops metadata. Rejects if it is not an image. */
export async function prepareImage(dataUrl: string): Promise<PreparedImage> {
  const img = new Image();
  img.src = dataUrl;
  try {
    await img.decode();
  } catch {
    throw new Error("That file is not an image DevPilot can read. Use PNG, JPEG or WebP.");
  }
  const [width, height] = scaledSize(img.naturalWidth, img.naturalHeight);
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const c = canvas.getContext("2d")!;
  // JPEG has no transparency; without this, transparent areas turn black.
  c.fillStyle = "#fff";
  c.fillRect(0, 0, width, height);
  c.drawImage(img, 0, 0, width, height);
  return { url: canvas.toDataURL("image/jpeg", 0.9), width, height, originalWidth: img.naturalWidth, originalHeight: img.naturalHeight };
}

export function readFile(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result));
    reader.onerror = () => reject(new Error("The file could not be read."));
    reader.readAsDataURL(file);
  });
}
