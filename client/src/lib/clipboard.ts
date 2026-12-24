/** Copies text, or text that still has to be fetched. */
export async function copyText(source: string | (() => Promise<string | null>)): Promise<void> {
  const text = typeof source === "string" ? source : await source();
  if (text === null) throw new Error("not text");
  await navigator.clipboard.writeText(text);
}
