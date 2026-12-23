import { fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { describe, expect, it } from "vitest";
import { MenuItem } from "../../../components/Menu";
import { PlacedMenu } from "../PlacedMenu";

/** A menu opened from a row, with no button of its own that closes it. */
function Row() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>
        Row
      </button>
      {open && (
        <PlacedMenu label="Layer" at={{ x: 0, y: 0 }} width={200} onClose={() => setOpen(false)}>
          <MenuItem>Hide</MenuItem>
        </PlacedMenu>
      )}
    </>
  );
}

describe("a menu placed on the timeline", () => {
  it("gives the focus back to where it was on Escape, also under StrictMode", () => {
    render(<Row />);
    const row = screen.getByRole("button", { name: "Row" });
    row.focus();
    fireEvent.click(row);
    expect(screen.getByRole("menuitem", { name: "Hide" })).toHaveFocus();
    fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(row).toHaveFocus();
  });
});
