/** Profile pictures are sent as a square this many pixels wide. */
export const AVATAR_SIZE = 256;
/** The most the app accepts for one (matches the core's limit). */
export const MAX_AVATAR_BYTES = 512 * 1024;

/**
 * Crops a picture to its middle square and shrinks it, so it's small enough to
 * reach everyone quickly. Animated pictures keep their first frame.
 */
export async function shrinkPicture(file: Blob): Promise<Uint8Array> {
  const image = await createImageBitmap(file).catch(() => {
    throw new Error("That file isn't a picture WIRED can read.");
  });
  const side = Math.min(image.width, image.height);
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = Math.min(AVATAR_SIZE, side);
  const draw = canvas.getContext("2d");
  if (!draw) throw new Error("Couldn't prepare the picture.");
  draw.imageSmoothingQuality = "high";
  draw.drawImage(
    image,
    (image.width - side) / 2,
    (image.height - side) / 2,
    side,
    side,
    0,
    0,
    canvas.width,
    canvas.height,
  );
  image.close();
  // WebP when the system can make it, PNG otherwise.
  const blob = await new Promise<Blob | null>((done) => canvas.toBlob(done, "image/webp", 0.9));
  if (!blob) throw new Error("Couldn't prepare the picture.");
  const bytes = new Uint8Array(await blob.arrayBuffer());
  if (bytes.length > MAX_AVATAR_BYTES) throw new Error("That picture is too detailed. Try another one.");
  return bytes;
}
