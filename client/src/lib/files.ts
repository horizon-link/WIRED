import type { FileView } from "../types";

export type FileKind = "image" | "video" | "audio" | "code" | "file";

const CODE = new Set([
  "c",
  "h",
  "cc",
  "cpp",
  "hpp",
  "cs",
  "go",
  "rs",
  "java",
  "kt",
  "kts",
  "swift",
  "py",
  "rb",
  "php",
  "lua",
  "js",
  "mjs",
  "cjs",
  "jsx",
  "ts",
  "tsx",
  "sh",
  "bash",
  "zsh",
  "fish",
  "ps1",
  "sql",
  "json",
  "yaml",
  "yml",
  "toml",
  "ini",
  "cfg",
  "conf",
  "xml",
  "html",
  "css",
  "scss",
  "md",
  "txt",
  "log",
  "csv",
  "diff",
  "patch",
  "vue",
  "svelte",
  "dart",
  "zig",
  "nim",
  "ex",
  "exs",
  "erl",
  "hs",
  "ml",
  "clj",
  "scala",
  "r",
  "gd",
  "glsl",
  "hlsl",
  "cmake",
  "gradle",
  "dockerfile",
  "makefile",
]);

const EXT_LANG: Record<string, string> = {
  h: "c",
  hpp: "cpp",
  cc: "cpp",
  cs: "csharp",
  rs: "rust",
  kt: "kotlin",
  kts: "kotlin",
  py: "python",
  rb: "ruby",
  mjs: "javascript",
  cjs: "javascript",
  js: "javascript",
  jsx: "javascript",
  ts: "typescript",
  tsx: "typescript",
  sh: "bash",
  zsh: "bash",
  fish: "bash",
  ps1: "powershell",
  yml: "yaml",
  toml: "ini",
  cfg: "ini",
  conf: "ini",
  html: "xml",
  vue: "xml",
  svelte: "xml",
  md: "markdown",
  txt: "plaintext",
  log: "plaintext",
  csv: "plaintext",
  patch: "diff",
  gd: "python",
  ex: "elixir",
  exs: "elixir",
};

export function extension(name: string): string {
  const lower = name.toLowerCase();
  if (lower === "dockerfile" || lower === "makefile") return lower;
  const dot = lower.lastIndexOf(".");
  return dot > 0 ? lower.slice(dot + 1) : "";
}

export function fileKind(file: Pick<FileView, "name" | "mime">): FileKind {
  const mime = file.mime.toLowerCase();
  if (mime.startsWith("image/") && mime !== "image/svg+xml") return "image";
  if (mime.startsWith("video/")) return "video";
  if (mime.startsWith("audio/")) return "audio";
  if (CODE.has(extension(file.name))) return "code";
  return "file";
}

/** The highlight.js language for a file name. */
export function languageFor(name: string): string {
  const ext = extension(name);
  return EXT_LANG[ext] ?? ext;
}
