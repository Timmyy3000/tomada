import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Answer } from "../Answer";
import { closeOpen, parseBlocks, parseSpans } from "../markdown";

describe("what an answer is written in", () => {
  it("reads headings, points with a bold lead, and the text after them", () => {
    const blocks = parseBlocks("## What I would change\n1. **Open faster**: The first cut comes at 0:07.\n\n2. **Vary the titles.** Five in a row.\n   - one\n   - two\n\n3. **Kyle** speaks first\n\nI can do all three.");
    expect(blocks.map((b) => b.kind)).toEqual(["heading", "list", "text"]);
    const list = blocks[1]!;
    if (list.kind !== "list") throw new Error("a list");
    expect(list.items.map((i) => [i.mark, i.lead])).toEqual([
      ["1", "Open faster"],
      ["2", "Vary the titles"],
      ["3", null], // bold inside a sentence isn't a lead
    ]);
    expect(list.items[0]!.blocks).toEqual([{ kind: "text", text: "The first cut comes at 0:07." }]);
    expect(list.items[1]!.blocks.map((b) => b.kind)).toEqual(["text", "list"]);
  });

  it("keeps code as it is, also while its end isn't written yet", () => {
    expect(parseBlocks("```ts\nconst a = `*b*`;\n\n# no heading\n```\nafter")).toEqual([
      { kind: "code", text: "const a = `*b*`;\n\n# no heading" },
      { kind: "text", text: "after" },
    ]);
    expect(parseBlocks("```\nhalf")).toEqual([{ kind: "code", text: "half" }]);
  });

  it("leaves signs that mean themselves alone", () => {
    for (const text of ["2 * 3 * 4", "5*3*2", "edit_apply and render_range", "C:\\Users\\me\\film.toma", "a ** b", "[no link] (here)"]) expect(parseSpans(text)).toEqual([{ kind: "text", text }]);
  });

  it("reads bold, italic, code and links", () => {
    expect(parseSpans("**a `b`** *c* [d](https://e.f/g) https://h.i/j.")).toEqual([
      { kind: "strong", spans: [{ kind: "text", text: "a " }, { kind: "code", text: "b" }] },
      { kind: "text", text: " " },
      { kind: "em", spans: [{ kind: "text", text: "c" }] },
      { kind: "text", text: " " },
      { kind: "link", href: "https://e.f/g", spans: [{ kind: "text", text: "d" }] },
      { kind: "text", text: " " },
      { kind: "link", href: "https://h.i/j", spans: [{ kind: "text", text: "https://h.i/j" }] },
      { kind: "text", text: "." },
    ]);
  });

  it("shows a bold start as bold before its end arrives", () => {
    expect(closeOpen("1. **Open fas")).toBe("1. **Open fas**");
    expect(closeOpen("1. **")).toBe("1. ");
    expect(closeOpen("**a** b")).toBe("**a** b");
  });

  it("never draws HTML, and a link doesn't leave the editor", () => {
    const { container } = render(<Answer text={'<img src=x onerror="alert(1)"> [here](javascript:alert(1))\n\n| At | What |\n|---|---|\n| 0:07 | Cut |'} />);
    expect(container.querySelector("img, a")).toBeNull();
    expect(container).toHaveTextContent("<img src=x");
    expect(screen.getByRole("button", { name: "here" })).toBeInTheDocument();
    expect(screen.getAllByRole("columnheader").map((c) => c.textContent)).toEqual(["At", "What"]);
    expect(screen.getByRole("cell", { name: "Cut" })).toBeInTheDocument();
  });
});
