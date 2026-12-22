/**
 * Tomada Dev: the second app developers run beside the released one, with its own identity, workspace and engine.
 * scripts/tomada-dev.ps1 sets these variables when it starts it. Null everywhere else, and always in a release:
 * `DEV` is false in every `vite build` and `MODE` is "production", so the bundler drops this and each branch on it.
 * Dev itself runs `vite build --mode devapp`: the interface as fast as a release's, not React's development build.
 */
const env = import.meta.env as Record<string, string | undefined>;

/** `contract` is what the linked engine reported when it was built: Dev expects that one, not engine-pin.json's. */
export const devApp: { workspace: string; contract: string; engine: string; build: string } | null =
  (import.meta.env.DEV || import.meta.env.MODE === "devapp") && env.VITE_TOMADA_DEV_WORKSPACE && env.VITE_TOMADA_DEV_CONTRACT
    ? { workspace: env.VITE_TOMADA_DEV_WORKSPACE, contract: env.VITE_TOMADA_DEV_CONTRACT, engine: `${env.VITE_TOMADA_DEV_CONTRACT} (${env.VITE_TOMADA_DEV_ENGINE})`, build: env.VITE_TOMADA_DEV_BUILD ?? "unknown" }
    : null;
