/**
 * The codec name a decoder wants, like "avc1.64002a", read from the picture
 * itself: profile, limits and level follow the start of its settings (SPS).
 */
export function codecOf(data: Uint8Array): string | null {
  for (let i = 0; i + 6 < data.length; i++) {
    if (data[i] === 0 && data[i + 1] === 0 && data[i + 2] === 1 && (data[i + 3] & 0x1f) === 7) {
      const hex = [data[i + 4], data[i + 5], data[i + 6]].map((b) => b.toString(16).padStart(2, "0"));
      return `avc1.${hex.join("")}`;
    }
  }
  return null;
}

/** One message from the app: a picture, or null when it's over. */
export interface ScreenFrame {
  /** Set when it's ready to show. `data` is I420 then, and H.264 otherwise. */
  size: { width: number; height: number } | null;
  key: boolean;
  /** Microseconds since the share began. */
  at: number;
  data: Uint8Array<ArrayBuffer>;
}

export function parseFrame(message: ArrayBuffer): ScreenFrame | null {
  if (message.byteLength < 10) return null;
  const view = new DataView(message);
  if (view.getUint8(0) === 2) {
    return {
      size: { width: view.getUint32(9, true), height: view.getUint32(13, true) },
      key: true,
      at: Number(view.getBigUint64(1, true)),
      data: new Uint8Array(message, 17),
    };
  }
  return {
    size: null,
    key: view.getUint8(0) === 1,
    at: Number(view.getBigUint64(1, true)),
    data: new Uint8Array(message, 9),
  };
}
