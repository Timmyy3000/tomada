import { describe, expect, it } from "vitest";
import { ENGINE_PIN, EXPECTED_ENGINE_CONTRACT, checkEngineContract, compareVersions, parsePin, parseVersion } from "../engineVersion";

describe("engine pin", () => {
  it("loads engine-pin.json", () => {
    expect(ENGINE_PIN.engineCommit).toMatch(/^[0-9a-f]{40}$/);
    expect(EXPECTED_ENGINE_CONTRACT).toBe(ENGINE_PIN.contractVersion);
    expect(parseVersion(EXPECTED_ENGINE_CONTRACT)).not.toBeNull();
  });

  it("rejects a malformed pin", () => {
    expect(() => parsePin('{"engineCommit":"a060d6b","contractVersion":"0.10.0"}')).toThrow(/40-character/);
    expect(() => parsePin(`{"engineCommit":"${"a".repeat(40)}","contractVersion":"ten"}`)).toThrow(/1.2.3/);
  });
});

describe("versions", () => {
  it("compares numerically", () => {
    expect(compareVersions("0.10.0", "0.9.0")).toBe(1);
    expect(compareVersions("0.9.0", "0.10.0")).toBe(-1);
    expect(compareVersions("v1.2.3", "1.2.3")).toBe(0);
    expect(() => compareVersions("x", "1.0.0")).toThrow();
  });

  it("accepts only the exact contract", () => {
    expect(checkEngineContract("0.10.0", "0.10.0")).toEqual({ ok: true });
    for (const other of ["0.10.1", "0.9.0", "0.11.0", "v0.10.0"]) {
      expect(checkEngineContract(other, "0.10.0").ok, other).toBe(false);
    }
    expect(checkEngineContract(undefined, "0.10.0")).toMatchObject({ ok: false, reason: expect.stringContaining("did not report") });
    expect(checkEngineContract("0.9.0", "0.10.0")).toMatchObject({ ok: false, reason: expect.stringContaining("older") });
  });
});
