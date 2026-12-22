import { afterEach, expect, it, vi } from "vitest";

afterEach(() => {
  vi.unstubAllEnvs();
  vi.resetModules();
});

it("Tomada Dev expects the contract of the engine it was built with; any other app, the pin", async () => {
  const load = async () => (vi.resetModules(), import("../engineVersion"));
  const released = await load();
  expect(released.EXPECTED_ENGINE_CONTRACT).toBe(released.ENGINE_PIN.contractVersion);
  vi.stubEnv("VITE_TOMADA_DEV_CONTRACT", "9.8.7");
  expect((await load()).EXPECTED_ENGINE_CONTRACT).toBe(released.ENGINE_PIN.contractVersion);
  vi.stubEnv("VITE_TOMADA_DEV_WORKSPACE", "E:\\films");
  expect((await load()).EXPECTED_ENGINE_CONTRACT).toBe("9.8.7");
  vi.stubEnv("DEV", false);
  expect((await load()).EXPECTED_ENGINE_CONTRACT).toBe(released.ENGINE_PIN.contractVersion);
});
