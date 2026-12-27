import { Box, ChartSpline, Layers, PersonStanding, Shapes, Sparkles, Type } from "lucide-react";
import { isGraph, whatAll, whatIs, type Layer } from "../domain/layers";

const ICONS: Record<string, typeof Type> = { Text: Type, Graphic: Shapes, "3D scene": Box, Effect: Sparkles, Character: PersonStanding };

/** The icon of what these layers are; of several kinds, that of graphics. */
export function LayerIcon({ of, size }: { of: readonly Layer[]; size: number }) {
  if (isGraph(of)) return <ChartSpline size={size} aria-hidden />;
  const what = whatAll(of);
  const Icon = what === undefined ? Shapes : (ICONS[what] ?? Layers);
  return <Icon size={size} aria-hidden />;
}
/** One thing on the timeline by what is in it: text, wherever there is some. */
export const mainly = (layers: readonly Layer[]): readonly Layer[] => {
  const text = layers.filter((l) => l.kind === "text");
  return text.length ? text : layers;
};
export const whatMainly = (layers: readonly Layer[]): string => whatAll(mainly(layers)) ?? whatIs({ kind: "vector" });
