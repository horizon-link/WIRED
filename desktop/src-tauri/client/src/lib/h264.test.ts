import { describe, expect, it } from "vitest";
import { codecOf, parseFrame } from "./h264";

describe("codecOf", () => {
  it("reads profile and level from the settings", () => {
    expect(codecOf(new Uint8Array([0, 0, 0, 1, 0x67, 0x42, 0xc0, 0x1f, 0x99]))).toBe("avc1.42c01f");
    // Something else comes first.
    expect(codecOf(new Uint8Array([0, 0, 1, 9, 0x10, 0, 0, 1, 0x27, 0x64, 0, 0x2a, 1]))).toBe("avc1.64002a");
  });

  it("finds nothing in an ordinary picture", () => {
    expect(codecOf(new Uint8Array([0, 0, 0, 1, 0x41, 1, 2, 3, 4]))).toBeNull();
  });
});

describe("parseFrame", () => {
  it("takes a message apart", () => {
    const message = new Uint8Array([1, 0x40, 0x42, 0x0f, 0, 0, 0, 0, 0, 7, 8]);
    const frame = parseFrame(message.buffer)!;
    expect(frame.key).toBe(true);
    expect(frame.at).toBe(1_000_000);
    expect([...frame.data]).toEqual([7, 8]);
  });

  it("reads the size of one that's ready to show", () => {
    const message = new Uint8Array([2, 5, 0, 0, 0, 0, 0, 0, 0, 0x80, 7, 0, 0, 0x38, 4, 0, 0, 9, 9]);
    const frame = parseFrame(message.buffer)!;
    expect(frame.size).toEqual({ width: 1920, height: 1080 });
    expect(frame.at).toBe(5);
    expect([...frame.data]).toEqual([9, 9]);
  });

  it("an empty one is the end", () => {
    expect(parseFrame(new ArrayBuffer(0))).toBeNull();
  });
});
