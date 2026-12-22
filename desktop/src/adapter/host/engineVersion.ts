import pinText from "../../../engine-pin.json?raw";
import { devApp } from "../../devApp";

/**
 * The engine pair this desktop build is tested against, from `engine-pin.json`.
 * The Windows test script reads the same file. The engine reports its contract
 * version in the MCP `initialize` reply as `serverInfo.contract`.
 */
export interface EnginePin {
  engineCommit: string;
  contractVersion: string;
}

export function parsePin(text: string): EnginePin {
  const raw: unknown = JSON.parse(text);
  if (typeof raw !== "object" || raw === null) throw new Error("engine-pin.json must be an object.");
  const { engineCommit, contractVersion } = raw as Record<string, unknown>;
  if (typeof engineCommit !== "string" || !/^[0-9a-f]{40}$/.test(engineCommit)) {
    throw new Error("engine-pin.json: engineCommit must be a full 40-character commit SHA.");
  }
  if (typeof contractVersion !== "string" || !parseVersion(contractVersion)) {
    throw new Error("engine-pin.json: contractVersion must look like 1.2.3.");
  }
  return { engineCommit, contractVersion };
}

export const ENGINE_PIN: EnginePin = parsePin(pinText);
/** The pin, exactly. Tomada Dev expects the contract of the engine it was built with instead. */
export const EXPECTED_ENGINE_CONTRACT: string = devApp?.contract ?? ENGINE_PIN.contractVersion;

/** Names the engine build, for what may be kept only as long as the same one draws it. Dev's local builds are each their own. */
export const ENGINE_BUILD: string = !devApp ? ENGINE_PIN.engineCommit : devApp.engine.includes("local changes") ? `${devApp.engine} ${Date.now().toString(36)}` : devApp.engine;

export type Version = readonly [major: number, minor: number, patch: number];

/** Parse "1.2.3" (a leading "v" and any "-pre"/"+build" suffix are ignored). */
export function parseVersion(text: string): Version | null {
  const m = /^v?(\d+)\.(\d+)\.(\d+)(?:[-+].*)?$/.exec(text.trim());
  if (!m) return null;
  return [Number(m[1]), Number(m[2]), Number(m[3])];
}

/** -1, 0 or 1, like a sort comparator. Throws on unparseable input. */
export function compareVersions(a: string, b: string): -1 | 0 | 1 {
  const va = parseVersion(a);
  const vb = parseVersion(b);
  if (!va || !vb) throw new Error(`Not a version: ${!va ? a : b}`);
  for (let i = 0; i < 3; i++) {
    if (va[i]! !== vb[i]!) return va[i]! < vb[i]! ? -1 : 1;
  }
  return 0;
}

export type VersionCheck = { ok: true } | { ok: false; reason: string };

/**
 * The engine must report exactly the pinned contract (core's rule: refuse
 * anything else). Bumping is a one-line change in `engine-pin.json`.
 */
export function checkEngineContract(actual: string | undefined | null, expected: string = EXPECTED_ENGINE_CONTRACT): VersionCheck {
  if (!actual) return { ok: false, reason: `The engine did not report a contract version (expected ${expected}).` };
  if (!parseVersion(actual)) return { ok: false, reason: `The engine reported an unreadable contract version "${actual}" (expected ${expected}).` };
  if (actual === expected) return { ok: true };
  const order = compareVersions(actual, expected);
  const direction = order < 0 ? "older than" : order > 0 ? "newer than" : "not exactly";
  return {
    ok: false,
    reason: `Engine contract ${actual} is ${direction} what this desktop build expects (${expected}). Rebuild the engine at the pinned commit ${ENGINE_PIN.engineCommit.slice(0, 12)}.`,
  };
}
