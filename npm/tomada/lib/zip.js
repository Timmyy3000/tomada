import { closeSync, openSync, readSync, statSync, writeFileSync } from "node:fs";
import { inflateRawSync } from "node:zlib";

/**
 * Take single files out of a .zip whose hash was checked: `wanted` maps the end of a name inside to where it goes. No
 * system has the same unzip program, and this needs only Node. Plain zips under 4 GB.
 */
export function unzip(zip, wanted) {
  const file = openSync(zip, "r");
  const read = (at, length) => {
    const into = Buffer.alloc(length);
    if (readSync(file, into, 0, length, at) !== length) throw new Error("the archive ends too early");
    return into;
  };
  try {
    const size = statSync(zip).size;
    const tail = read(Math.max(0, size - 65557), Math.min(size, 65557));
    const end = tail.lastIndexOf(Buffer.from([0x50, 0x4b, 5, 6]));
    if (end < 0) throw new Error("this is no zip archive");
    const list = read(tail.readUInt32LE(end + 16), tail.readUInt32LE(end + 12));
    const left = new Map(Object.entries(wanted));
    for (let at = 0; at < list.length && left.size; ) {
      if (list.readUInt32LE(at) !== 0x02014b50) throw new Error("the archive's list can't be read");
      const [method, packed, full] = [list.readUInt16LE(at + 10), list.readUInt32LE(at + 20), list.readUInt32LE(at + 24)];
      const [nameLength, extra, comment, start] = [list.readUInt16LE(at + 28), list.readUInt16LE(at + 30), list.readUInt16LE(at + 32), list.readUInt32LE(at + 42)];
      const name = list.toString("utf8", at + 46, at + 46 + nameLength);
      at += 46 + nameLength + extra + comment;
      const match = [...left.keys()].find((end) => name === end || name.endsWith(`/${end}`));
      if (!match) continue;
      const head = read(start, 30);
      const data = read(start + 30 + head.readUInt16LE(26) + head.readUInt16LE(28), packed);
      const bytes = method === 0 ? data : method === 8 ? inflateRawSync(data, { maxOutputLength: full + 1 }) : null;
      if (!bytes || bytes.length !== full) throw new Error(`${name} in the archive can't be read`);
      writeFileSync(left.get(match), bytes, { mode: 0o755 });
      left.delete(match);
    }
    if (left.size) throw new Error(`the archive has no ${[...left.keys()].join(" or ")}`);
  } finally {
    closeSync(file);
  }
}
