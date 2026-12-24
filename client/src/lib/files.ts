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
  "svg",
]);

/** Not worth trying to read as text, even when small. */
const NOT_TEXT = new Set(["pdf", "rtf", "ps", "eps", "zip", "gz", "7z", "rar", "exe", "msi", "docx", "xlsx", "pptx"]);
const MAX_TEXT_GUESS = 1024 * 1024;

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
  svg: "xml",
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

/** Whether to show the start of it. What isn't really text falls back to a plain file. */
export function mayBeText(file: Pick<FileView, "name" | "mime" | "size">): boolean {
  const kind = fileKind(file);
  if (kind !== "file") return kind === "code";
  if (file.size === 0 || NOT_TEXT.has(extension(file.name))) return false;
  return file.mime.toLowerCase().startsWith("text/") || file.size <= MAX_TEXT_GUESS;
}

/** Long lines of writing wrap. Code, tables and logs scroll sideways. */
export function wrapsLines(name: string): boolean {
  const lang = languageFor(name);
  return lang === "markdown" || (lang === "plaintext" && !["csv", "tsv", "log"].includes(extension(name)));
}

/** The highlight.js language for a file name. */
export function languageFor(name: string): string {
  const ext = extension(name);
  if (!CODE.has(ext)) return "plaintext";
  return EXT_LANG[ext] ?? ext;
}
