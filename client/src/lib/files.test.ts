import { describe, expect, it } from "vitest";
import { fileKind, languageFor, mayBeText, wrapsLines } from "./files";

describe("file kinds", () => {
  it("knows what to preview", () => {
    expect(fileKind({ name: "a.png", mime: "image/png" })).toBe("image");
    expect(fileKind({ name: "a.svg", mime: "image/svg+xml" })).toBe("code");
    expect(fileKind({ name: "clip.webm", mime: "video/webm" })).toBe("video");
    expect(fileKind({ name: "main.rs", mime: "application/rls-services+xml" })).toBe("code");
    expect(fileKind({ name: "Dockerfile", mime: "application/octet-stream" })).toBe("code");
    expect(fileKind({ name: "notes.pdf", mime: "application/pdf" })).toBe("file");
  });

  it("tries small files it doesn't know as text", () => {
    const file = (name: string, size: number, mime = "application/octet-stream") => mayBeText({ name, size, mime });
    expect(file("notes", 200)).toBe(true);
    expect(file("movie.srt", 90_000, "application/x-subrip")).toBe(true);
    expect(file("big.bin", 50 * 1024 * 1024)).toBe(false);
    expect(file("paper.pdf", 200, "application/pdf")).toBe(false);
    expect(file("clip.webm", 200, "video/webm")).toBe(false);
    expect(file("empty.txt2", 0)).toBe(false);
  });

  it("wraps writing, not code or tables", () => {
    expect(wrapsLines("list.txt")).toBe(true);
    expect(wrapsLines("README.md")).toBe(true);
    expect(wrapsLines("data.csv")).toBe(false);
    expect(wrapsLines("main.rs")).toBe(false);
  });

  it("picks a language", () => {
    expect(languageFor("main.rs")).toBe("rust");
    expect(languageFor("app.tsx")).toBe("typescript");
    expect(languageFor("x.go")).toBe("go");
    expect(languageFor("notes")).toBe("plaintext");
  });
});
