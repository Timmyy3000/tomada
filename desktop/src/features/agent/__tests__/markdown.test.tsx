import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Answer } from "../Answer";
import * as markdown from "../markdown";
import { address, closeOpen, misleads, pieces, withAddresses } from "../markdown";

vi.setConfig({ testTimeout: 60_000 });
afterEach(() => vi.restoreAllMocks());

const drawn = (text: string, live = false) => render(<Answer text={text} live={live} />).container;
const links = () => screen.queryAllByRole("button").map((b) => b.textContent);

describe("how an answer is drawn", () => {
  it("draws headings, points with a bold lead, and the text after them", () => {
    const c = drawn("## What I would change\n1. **Open faster**: The first cut comes at 0:07.\n\n2. **Vary the titles.** Five in a row.\n   - one\n   - two\n\n3. **Kyle** speaks first\n\nI can do all three.");
    expect(screen.getByRole("heading", { name: "What I would change" })).toBeInTheDocument();
    const points = [...c.querySelectorAll("ol > li")];
    expect(points.map((p) => p.querySelector("span")!.textContent)).toEqual(["1", "2", "3"]);
    // On a line of its own; bold inside a sentence isn't a lead.
    expect(points.map((p) => p.querySelector("div > strong")?.textContent)).toEqual(["Open faster", "Vary the titles", undefined]);
    expect(points[0]!.querySelector("p")).toHaveTextContent(/^The first cut comes at 0:07\.$/);
    expect(points[1]!.querySelectorAll("ul > li")).toHaveLength(2);
    expect(points[2]!.querySelector("p")).toHaveTextContent("Kyle speaks first");
    expect(c.querySelector("ol + p")).toHaveTextContent("I can do all three.");
  });

  it("draws bold, italic, struck out, code and tables", () => {
    const c = drawn("**a `b`** *c* ~~d~~\n\n| At | What |\n|---|---|\n| 0:07 | Cut | and more |\n| 0:09 |\n\n---");
    expect(c.querySelector("strong")!.innerHTML).toBe("a <code>b</code>");
    expect([c.querySelector("em")!.textContent, c.querySelector("del")!.textContent]).toEqual(["c", "d"]);
    expect(screen.getAllByRole("columnheader").map((h) => h.textContent)).toEqual(["At", "What", ""]);
    // A row with more than the header has loses nothing.
    expect(screen.getAllByRole("cell").map((h) => h.textContent)).toEqual(["0:07", "Cut", "and more", "0:09", ""]);
    expect(screen.getAllByRole("cell").at(-1)).toHaveAttribute("colspan", "2");
    expect(c.querySelector("hr")).not.toBeNull();
  });

  it("keeps code as it is, says what stands after its signs, and needs no end", () => {
    expect(pieces("before\n```ts\nconst a = `*b*`;\n\n# no heading\n```\nafter")).toEqual([
      { kind: "markdown", text: "before" },
      { kind: "code", info: "ts", text: "const a = `*b*`;\n\n# no heading" },
      { kind: "markdown", text: "after" },
    ]);
    expect(pieces("```\nx ** y")).toEqual([{ kind: "code", info: "", text: "x ** y" }]);
    expect(drawn("```\nx ** y", true).textContent).toBe("x ** y");
    expect(drawn("```sh rm -rf /\necho hello\n```").textContent).toBe("sh rm -rf /\necho hello");
    expect(drawn("```ts\n1\n```").textContent).toBe("1");
  });

  it("leaves signs that mean themselves, and HTML, as the text they are", () => {
    for (const text of ["2 * 3 * 4", "5*3*2", "edit_apply and render_range", "C:\\Users\\me\\film.toma", "a ** b", "[no link] (here)", "[a]: https", "<b>bold</b> <!-- hidden -->", '<img src=x onerror="alert(1)">', "<script>\nalert(1)\n</script>"]) {
      const c = drawn(text);
      expect(c.textContent).toBe(text);
      expect(c.querySelector("img, b, script, a, em, strong")).toBeNull();
    }
    expect(drawn("In C:\\Users\\me\\.cache\\_raw, and \\*so\\*.").textContent).toBe("In C:\\Users\\me\\.cache\\_raw, and *so*.");
    expect(drawn("# Use C#").querySelector("h3")!.textContent).toBe("Use C#");
  });

  it("shows a bold start as bold before its end arrives, and never adds signs to code", () => {
    expect(closeOpen("1. **Open fas")).toBe("1. **Open fas**");
    expect(closeOpen("1. **Open*")).toBe("1. **Open**");
    expect(closeOpen("1. **")).toBe("1. ");
    for (const same of ["**a** b", "a ** b", "see `x **y", "`**` done", "- a\n  ```\n  x **y"]) expect(closeOpen(same)).toBe(same);
  });
});

describe("links in an answer", () => {
  it("are web and mail addresses only; anything else stays to be read", () => {
    expect(address("https://e.f/g")).toEqual({ href: "https://e.f/g", owner: "e.f" });
    expect(address("mailto:a@b.co")?.owner).toBe("a@b.co");
    for (const no of ["", "powershell", "javascript:alert(1)", "file:///C:/a", "C:/a.txt", "/a", "data:text/html,x", "https://"]) expect(address(no)).toBeNull();
    const text = "[here](javascript:alert) [run](powershell) [empty]() [file](C:/me/a.txt)";
    expect(drawn(text).textContent).toBe(text);
    expect(links()).toEqual([]);
  });

  it("copy the address they show, also when their words are another one", async () => {
    const writeText = vi.fn(async () => {});
    vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
    const c = drawn("[https://bank.com/login](https://evil.example/x)");
    expect(links()).toEqual(["https://bank.com/login"]); // one link, not one in another
    expect(c).toHaveTextContent("https://bank.com/login (evil.example)");
    await act(async () => fireEvent.click(screen.getByRole("button")));
    expect(writeText.mock.calls).toEqual([["https://evil.example/x"]]);
    expect(c).toHaveTextContent("Address copied");
    vi.unstubAllGlobals();
  });

  it("say where they lead when their words name another place", () => {
    expect(misleads("bank.com", "evil.example")).toBe(true);
    expect(misleads("bаnk.com", "xn--bnk-6cd.com")).toBe(true); // a Cyrillic letter in it
    expect(misleads("https://bank.com@evil.example", "evil.example")).toBe(true);
    for (const fine of ["the guide", "www.e.f/g", "https://e.co/a/b?c", "version 1.2"]) expect(misleads(fine, fine.includes("e.co") ? "e.co" : "e.f")).toBe(false);
  });

  it.each([
    ["[https://bank.&#8203;com/login](https://evil.example)", "https://bank.com/login (evil.example)"],
    ["[https://bank.\u200Bcom/login](https://evil.example)", "https://bank.com/login (evil.example)"],
    ["[bank\u2060.com](https://evil.example)", "bank.com (evil.example)"],
    ["[ba\u00ADnk.com](https://evil.example)", "bank.com (evil.example)"],
    ["[a&#x202E;b](https://evil.example)", "ab"],
    ["[http://10.0.0.1/login](https://evil.example)", "http://10.0.0.1/login (evil.example)"],
    ["[10.0.0.1:80](https://evil.example)", "10.0.0.1:80 (evil.example)"],
    ["[localhost](https://evil.example)", "localhost (evil.example)"],
    ["[http://localhost:3000](https://evil.example)", "http://localhost:3000 (evil.example)"],
    ["[https://intranet/x](https://evil.example)", "https://intranet/x (evil.example)"],
    ["[![https://bank.com](https://bank.com)](https://evil.example)", "![https://bank.com](https://bank.com) (evil.example)"],
    ["![bank.com](https://evil.example)", "bank.com (evil.example)"],
    ["[http://10.0.0.1/a](http://10.0.0.1/b)", "http://10.0.0.1/a"],
    ["[](https://evil.example/x)", "https://evil.example/x"],
    ["[&#8203;](https://evil.example/x)", "https://evil.example/x"],
  ])("show where they lead, whatever is hidden in %j", (text, shown) => {
    expect(drawn(text).textContent).toBe(shown);
  });

  it("copy a mail address without what is hidden behind it", () => {
    expect(address("mailto:a@b.co?bcc=c@d.co&body=x")).toEqual({ href: "a@b.co", owner: "a@b.co" });
  });

  it("keep their own brackets and leave the sentence's signs", () => {
    expect(withAddresses("See https://e.f/a_(b), or (https://h.i/j).")).toEqual(["See ", "https://e.f/a_(b)", ", or (", "https://h.i/j", ")."]);
  });

  it("have no characters that turn the direction of the text", () => {
    expect(drawn("a\u202Eb [x\u2066y](https://e.f/\u200Fg) `\u202Dc`").textContent).toBe("ab xy c");
    expect(drawn("```\na\u202Eb\n```").textContent).toBe("ab");
    expect(drawn("a&#x202E;b").textContent).toBe("ab");
  });
});

describe("an answer that means harm, or is only very long", () => {
  const KB100 = 100 * 1024;
  const fill = (s: string) => s.repeat(Math.ceil(KB100 / s.length));
  const letters = (t: string) => t.replace(/[^a-z0]/g, "").length;
  // Each took from seconds to minutes in a reader without limits. Here a fraction of one: the limit is for a slow machine.
  it.each(["`", "[", "![", "**a ", "*a_ ", ">", "> ", "- ", "- a ", "* ", "1. ", "[a](", "<", "<a ", "~~a ", "| ", "|a|\n|-|\n", "&", "\\", "- a\n", "> a\n", "[a](x)", "a\n", "a\n\n", "**a *b\n\n", "- a\n\n", "https://", "https://a.b/(", "a.b-", "```\n", "((((", "  - a\n"])("draws 100 KB of %j in time, and all of it", (s) => {
    const text = fill(s);
    const t = performance.now();
    const c = drawn(text, true);
    expect(performance.now() - t).toBeLessThan(10_000);
    expect(letters(c.textContent!)).toBe(letters(text));
  });

  // The worst that is still read as Markdown: blocks right under the limits, one after another.
  it.each(["*a_ ", "**a ", "[a](", "[", "`", "~~a ", "<a ", "&", "- a\n", "1. a\n", "> a\n", "a\n", "| a |\n"])("draws 100 KB of blocks of %j in time", (s) => {
    const signs = s.match(/[*_~[\]<>&`\\]/g)?.length ?? 0;
    const block = (s.startsWith("|") ? "| a |\n|---|\n" : s === "`" ? "a " : "") + s.repeat(s.endsWith("\n") ? 390 : Math.floor(390 / signs));
    const text = fill(`${block}\n\nword\n\n`);
    const t = performance.now();
    drawn(text, true);
    expect(performance.now() - t).toBeLessThan(20_000);
  });

  it("draws a table far wider than its rows in time, as typed", () => {
    const text = `${"|a".repeat(1900)}|\n${"|-".repeat(1900)}|\n${"a\n".repeat(390)}`;
    const t = performance.now();
    const c = drawn(text, true);
    expect(performance.now() - t).toBeLessThan(10_000);
    expect(c.querySelectorAll("td, th")).toHaveLength(0);
    expect(letters(c.textContent!)).toBe(letters(text));
    // Below the limit of signs, above that of cells.
    const wide = `${"|a".repeat(300)}|\n${"|-".repeat(300)}|\n${"a\n".repeat(100)}`;
    expect(drawn(wide).querySelectorAll("td, th")).toHaveLength(0);
    expect(drawn(`|a|b|c|\n|-|-|-|\n${"|a|b|c|\n".repeat(200)}`).querySelectorAll("td")).toHaveLength(600);
  });

  it.each(["\u2028", "\u2029", " \u2028x"])("draws 100 KB of backticks before %j in time", (end) => {
    const t = performance.now();
    drawn(`${"`".repeat(KB100)}${end}`, true);
    expect(performance.now() - t).toBeLessThan(10_000);
  });

  it("draws many lengths of backticks in time", () => {
    const text = Array.from({ length: 700 }, (_, i) => "`".repeat((i % 300) + 1)).join(" ");
    const t = performance.now();
    drawn(text);
    expect(performance.now() - t).toBeLessThan(10_000);
  });

  it("stops at a depth, and shows the rest as typed", () => {
    const deep = Array.from({ length: 60 }, (_, i) => `${"  ".repeat(i)}- p${i}`).join("\n");
    const c = drawn(deep);
    expect(c.querySelectorAll("ul").length).toBeLessThan(12);
    for (const p of ["p0", "p30", "p59"]) expect(c).toHaveTextContent(p);
  });

  it("falls back to the plain words when drawing fails", () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    vi.spyOn(markdown, "read").mockImplementation(() => {
      throw new Error("no");
    });
    expect(drawn("**still** here").textContent).toBe("**still** here");
  });

  it("reads only the last block again while it grows", () => {
    const read = vi.spyOn(markdown, "read");
    const { rerender } = render(<Answer text={"One.\n\nTwo.\n\nThr"} live />);
    // Which blocks, not how often: StrictMode renders each twice.
    const asked = () => [...new Set(read.mock.calls.map(([text]) => text))];
    expect(asked()).toEqual(["One.", "Two.", "Thr"]);
    read.mockClear();
    rerender(<Answer text={"One.\n\nTwo.\n\nThree **bo"} live />);
    expect(asked()).toEqual(["Three **bo**"]);
  });
});
