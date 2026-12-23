import { describe, expect, it } from "vitest";
import { modelName, shortModelName } from "../modelName";

describe("model names in normal words", () => {
  it.each([
    ["gpt-6.3-astra", undefined, "GPT 6.3 Astra"],
    ["GPT-6.3-Astra", "gpt-6.3-astra", "GPT 6.3 Astra"],
    ["GPT-5.1-Codex-Max", "gpt-5.1-codex-max", "GPT 5.1 Codex Max"],
    ["gpt-5.1-2025-11-13", undefined, "GPT 5.1"],
    ["o4-mini", undefined, "o4 Mini"],
    ["Opus", "claude-opus-5-6", "Claude Opus 5.6"],
    ["Opus 5.6", "claude-opus-5-6", "Claude Opus 5.6"],
    ["Claude Opus 5.6", "claude-opus-5-6", "Claude Opus 5.6"],
    ["claude-opus-5-6[1m]", "claude-opus-5-6[1m]", "Claude Opus 5.6 (1M)"],
    ["Opus", "claude-opus-5-6[1m]", "Claude Opus 5.6 (1M)"],
    ["Opus (1M)", "claude-opus-5-6", "Claude Opus 5.6 (1M)"],
    ["Opus (1M context)", "claude-opus-5-6[1m]", "Claude Opus 5.6 (1M context)"],
    ["Sonnet", "us.anthropic.claude-3-5-sonnet-20241022-v2:0", "Claude 3.5 Sonnet"],
    ["Default (recommended)", "claude-opus-5-6", "Default (recommended)"],
    ["Codex default", "house-model", "Codex default"],
  ])("%s (%s) is %s", (name, exact, shown) => expect(modelName(name, exact)).toBe(shown));

  it("leaves the maker out where its mark says it", () => {
    expect(["Claude Opus 5.6", "GPT 6.3 Astra", "o4 Mini", "House Model", "Claude Code default", "Codex default", "Default (recommended)"].map(shortModelName)).toEqual(["Opus 5.6", "6.3 Astra", "o4 Mini", "House Model", "Default", "Default", "Default (recommended)"]);
  });

  it("shows a name it doesn't know in words too, and never as nothing", () => {
    expect(modelName("house-model")).toBe("House Model");
    expect(modelName("gateway/gpt-oss-120b")).toBe("GPT OSS 120B");
    expect(modelName("gw/custom:1", "gw/custom:1")).toBe("Custom 1");
    expect(modelName("Fast local model")).toBe("Fast local model");
    expect(modelName("--")).toBe("--");
  });
});
