/** Profile pictures are sent as a square this many pixels wide. */
export const AVATAR_SIZE = 256;
/** The most the app accepts for one (matches the core's limit). */
export const MAX_AVATAR_BYTES = 512 * 1024;

/** A square part of a picture, in the picture's own pixels. */
export interface Crop {
  x: number;
  y: number;
  side: number;
}

/** Opens a picture the same way the window shows it (turned upright, like the cropper). */
function load(file: Blob): Promise<HTMLImageElement> {
  const url = URL.createObjectURL(file);
  return new Promise((done, fail) => {
    const img = new Image();
    img.onload = () => done(img);
    img.onerror = () => fail(new Error("That file isn't a picture WIRED can read."));
    img.src = url;
  }).finally(() => URL.revokeObjectURL(url)) as Promise<HTMLImageElement>;
}

/**
 * Cuts out the chosen square (the middle one if none) and shrinks it, so it's
 * small enough to reach everyone quickly. Animated pictures keep their first frame.
 */
export async function shrinkPicture(file: Blob, crop?: Crop): Promise<Uint8Array> {
  const image = await load(file);
  const width = image.naturalWidth;
  const height = image.naturalHeight;
  const middle = Math.min(width, height);
  const part = crop ?? { x: (width - middle) / 2, y: (height - middle) / 2, side: middle };
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = Math.max(1, Math.round(Math.min(AVATAR_SIZE, part.side)));
  const draw = canvas.getContext("2d");
  if (!draw) throw new Error("Couldn't prepare the picture.");
  draw.imageSmoothingQuality = "high";
  draw.drawImage(image, part.x, part.y, part.side, part.side, 0, 0, canvas.width, canvas.height);
  // WebP when the system can make it, PNG otherwise.
  const blob = await new Promise<Blob | null>((done) => canvas.toBlob(done, "image/webp", 0.9));
  if (!blob) throw new Error("Couldn't prepare the picture.");
  const bytes = new Uint8Array(await blob.arrayBuffer());
  if (bytes.length > MAX_AVATAR_BYTES) throw new Error("That picture is too detailed. Try another one.");
  return bytes;
}
