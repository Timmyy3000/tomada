import { invoke, isTauri } from "@tauri-apps/api/core";

/**
 * A line in the app's log on this computer (src-tauri/src/log.rs), for finding out afterwards what was on the screen.
 * Fixed words, codes and numbers only: never a file's name or words from a project.
 */
export function note(text: string): void {
  let here = false;
  try {
    here = isTauri();
  } catch {
    // Not in the desktop app.
  }
  if (here) void invoke("log_note", { text }).catch(() => {});
}

/** Which card the page itself is drawn on, asked once at the start. */
export function noteScreenCard(): void {
  try {
    const gl = document.createElement("canvas").getContext("webgl");
    const names = gl?.getExtension("WEBGL_debug_renderer_info");
    note(`page drawn by ${gl && names ? String(gl.getParameter(names.UNMASKED_RENDERER_WEBGL)).replace(/[\\/]/g, "-") : "no graphics card"}`);
    gl?.getExtension("WEBGL_lose_context")?.loseContext();
  } catch {
    // Only for the log.
  }
}
