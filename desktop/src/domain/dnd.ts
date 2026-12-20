import type { ReferenceTarget } from "./types";

/**
 * Drag payloads shared between panels. Media list → timeline uses ASSET;
 * timeline clip / track header / ruler range → Agent composer uses REFERENCE.
 * Dropping a reference never changes the cut.
 */
export const DND_ASSET = "application/x-tomada-asset";
export const DND_REFERENCE = "application/x-tomada-reference";

export interface AssetDragPayload {
  assetId: string;
}

export function setReferenceDrag(dt: DataTransfer, target: ReferenceTarget) {
  dt.setData(DND_REFERENCE, JSON.stringify(target));
  dt.setData("text/plain", target.label);
  dt.effectAllowed = "copyMove";
}

export function readReferenceDrag(dt: DataTransfer): ReferenceTarget | null {
  try {
    const raw = dt.getData(DND_REFERENCE);
    return raw ? (JSON.parse(raw) as ReferenceTarget) : null;
  } catch {
    return null;
  }
}
