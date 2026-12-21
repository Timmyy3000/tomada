import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import type { Clip } from "../../../domain/types";
import { FxBadge } from "../FxBadge";

const clip: Clip = { id: "c", trackId: "t", assetId: "m", start: 0, sourceIn: 0, duration: 30 };

describe("clip fx badge (17B)", () => {
  it("shows while an effect is on, and not for no effects or bypassed ones only", () => {
    const { rerender } = render(<FxBadge clip={clip} />);
    expect(screen.queryByText("fx")).toBeNull();
    rerender(<FxBadge clip={{ ...clip, effects: [{ id: "fx1", effect: "blur", radius: 12, bypass: true }] }} />);
    expect(screen.queryByText("fx")).toBeNull();
    rerender(<FxBadge clip={{ ...clip, effects: [{ id: "fx1", effect: "blur", radius: 12, bypass: true }, { id: "fx2", effect: "blur", radius: 4 }] }} />);
    expect(screen.getByText("fx")).toBeInTheDocument();
  });
});
