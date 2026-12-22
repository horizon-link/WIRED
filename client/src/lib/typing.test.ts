import { describe, expect, it } from "vitest";
import { expireTyping, startTyping, stopTyping, typingText, TYPING_FOR_MS } from "./typing";

describe("typing", () => {
  it("says who's typing", () => {
    expect(typingText([])).toBe("");
    expect(typingText(["kei"])).toBe("kei is typing…");
    expect(typingText(["kei", "rei"])).toBe("kei and rei are typing…");
    expect(typingText(["kei", "rei", "mika"])).toBe("kei, rei and mika are typing…");
    expect(typingText(["a", "b", "c", "d"])).toBe("Several people are typing…");
  });

  it("forgets people who went quiet or sent their message", () => {
    let t = startTyping({}, "chat", "kei", 1000);
    t = startTyping(t, "chat", "rei", 3000);
    expect(Object.keys(t.chat)).toEqual(["kei", "rei"]);
    t = expireTyping(t, 1000 + TYPING_FOR_MS);
    expect(Object.keys(t.chat)).toEqual(["rei"]);
    t = stopTyping(t, "chat", "rei");
    expect(expireTyping(t, 0)).toEqual({});
  });

  it("keeps the same object when nothing changed", () => {
    const t = startTyping({}, "chat", "kei", 1000);
    expect(expireTyping(t, 1000)).toBe(t);
  });
});
