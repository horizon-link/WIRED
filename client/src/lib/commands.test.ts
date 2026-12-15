import { describe, expect, it } from "vitest";
import { parseCommand } from "./commands";

describe("parseCommand", () => {
  it("recognises known commands, case-insensitively", () => {
    expect(parseCommand(".clear")).toEqual({ name: "clear" });
    expect(parseCommand("  .HELP  ")).toEqual({ name: "help" });
    expect(parseCommand(".who now")).toEqual({ name: "who" });
  });
  it("flags unknown commands", () => {
    expect(parseCommand(".nuke")).toEqual({ name: "unknown", raw: ".nuke" });
  });
  it("leaves ordinary text that starts with a dot alone", () => {
    expect(parseCommand("...")).toBeNull();
    expect(parseCommand(".5 dollars")).toBeNull();
    expect(parseCommand("hello .clear")).toBeNull();
  });
});
