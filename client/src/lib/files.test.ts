import { describe, expect, it } from "vitest";
import { fileKind, languageFor } from "./files";

describe("file kinds", () => {
  it("knows what to preview", () => {
    expect(fileKind({ name: "a.png", mime: "image/png" })).toBe("image");
    expect(fileKind({ name: "a.svg", mime: "image/svg+xml" })).toBe("file");
    expect(fileKind({ name: "clip.webm", mime: "video/webm" })).toBe("video");
    expect(fileKind({ name: "main.rs", mime: "application/rls-services+xml" })).toBe("code");
    expect(fileKind({ name: "Dockerfile", mime: "application/octet-stream" })).toBe("code");
    expect(fileKind({ name: "notes.pdf", mime: "application/pdf" })).toBe("file");
  });

  it("picks a language", () => {
    expect(languageFor("main.rs")).toBe("rust");
    expect(languageFor("app.tsx")).toBe("typescript");
    expect(languageFor("x.go")).toBe("go");
  });
});
