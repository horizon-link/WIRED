import { describe, expect, it } from "vitest";
import { coalesce } from "./coalesce";

describe("coalesce", () => {
  it("turns a flood into two runs, the last one seeing the latest", async () => {
    let value = 0;
    const seen: number[] = [];
    const run = coalesce(async () => {
      const now = value;
      await new Promise((done) => setTimeout(done, 5));
      seen.push(now);
    }, 1);
    const all: Promise<void>[] = [];
    for (let i = 1; i <= 100; i++) {
      value = i;
      all.push(run());
    }
    await Promise.all(all);
    expect(seen).toEqual([1, 100]);
    await run();
    expect(seen).toHaveLength(3);
  });

  it("keeps going after a failure", async () => {
    let calls = 0;
    const run = coalesce(async () => {
      calls += 1;
      if (calls === 1) throw new Error("no");
    }, 1);
    const [first, second] = [run(), run()];
    await expect(first).rejects.toThrow("no");
    await second;
    expect(calls).toBe(2);
  });
});
