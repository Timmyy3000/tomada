//! Makes small fonts by hand, sound ones and others that would keep an engine busy for ever.
#![allow(dead_code)]

pub fn be16(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// A font of 1000 units with `glyphs` glyphs in which A is glyph 1, of these outlines.
pub fn font(glyphs: u16, outlines: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
    let mut cmap = be16(&[0, 1, 3, 10]);
    for v in [12u32, 12 << 16, 28, 0, 1, 'A' as u32, 'A' as u32, 1] {
        cmap.extend(v.to_be_bytes());
    }
    with_map(glyphs, outlines, cmap)
}

/// One with this map from characters to letters.
pub fn with_map(glyphs: u16, outlines: Vec<([u8; 4], Vec<u8>)>, cmap: Vec<u8>) -> Vec<u8> {
    let of_type = outlines.iter().any(|(name, _)| name == b"CFF ");
    let mut head = vec![0u8; 54];
    head[..4].copy_from_slice(&[0, 1, 0, 0]);
    head[12..16].copy_from_slice(&0x5f0f_3cf5u32.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    head[51] = 1;
    let mut maxp = if of_type { vec![0, 0, 0x50, 0] } else { vec![0, 1, 0, 0] };
    maxp.extend(glyphs.to_be_bytes());
    if !of_type {
        maxp.resize(32, 0);
    }
    let mut hhea = vec![0u8; 36];
    hhea[..4].copy_from_slice(&[0, 1, 0, 0]);
    hhea[4..8].copy_from_slice(&be16(&[800, (-200i16) as u16]));
    hhea[34..36].copy_from_slice(&glyphs.to_be_bytes());
    let mut tables = outlines;
    tables.extend([(*b"head", head), (*b"maxp", maxp), (*b"hhea", hhea), (*b"cmap", cmap), (*b"hmtx", be16(&[600, 0].repeat(glyphs as usize)))]);
    tables.sort_by_key(|t| t.0);
    let mut out = if of_type { b"OTTO".to_vec() } else { vec![0, 1, 0, 0] };
    out.extend(be16(&[tables.len() as u16, 0, 0, 0]));
    let mut at = 12 + 16 * tables.len();
    for (name, data) in &tables {
        out.extend(name);
        [0, at as u32, data.len() as u32].iter().for_each(|v| out.extend(v.to_be_bytes()));
        at += data.len().next_multiple_of(4);
    }
    for (_, data) in &tables {
        out.extend(data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}

/// TrueType: each glyph is the next one twice, `deep` times, and the last has
/// so many points. `cut`: each says that one more part follows, where its data ends.
pub fn parts(deep: u16, points: u16, cut: bool) -> Vec<u8> {
    let mut glyphs = vec![Vec::new()];
    for i in 1..=deep {
        let last = if cut { 0x22 } else { 0x02 };
        glyphs.push(be16(&[0xffff, 0, 0, 0, 0, 0x22, i + 1, 0, last, i + 1, 0]));
    }
    let mut leaf = be16(&[1, 0, 0, 500, 700, points - 1, 0]);
    // On the curve, a byte across and a byte up: right and up, then left and down.
    leaf.extend((0..points).map(|i| if i % 2 == 0 { 0x37u8 } else { 0x07 }));
    leaf.extend((0..points).map(|i| 100 + (i % 90) as u8));
    leaf.extend((0..points).map(|i| 90 + (i % 97) as u8));
    leaf.resize(leaf.len().next_multiple_of(2), 0);
    glyphs.push(leaf);
    of_parts(&glyphs)
}

/// A letter of 64 zigzags that lie over each other, whose peaks are all of other heights.
pub fn peaks() -> Vec<u8> {
    let mut glyphs = vec![Vec::new()];
    (1..=6).for_each(|i| glyphs.push(be16(&[0xffff, 0, 0, 0, 0, 0x22, i + 1, 0, 0x02, i + 1, 0])));
    let points = 1500u16;
    let tall = |i: u16| if i % 2 == 0 { 1000 + (i * 7 % 1000) as i16 } else { -((i as u32 * 11 % 1000) as i16) };
    let mut leaf = be16(&[1, 0, 0, 500, 700, points - 1, 0]);
    leaf.extend((0..points).map(|_| 1u8));
    // A word across and a word up for each.
    (0..points).for_each(|_| leaf.extend(1i16.to_be_bytes()));
    (0..points).for_each(|i| leaf.extend((tall(i) - if i == 0 { 0 } else { tall(i - 1) }).to_be_bytes()));
    leaf.resize(leaf.len().next_multiple_of(2), 0);
    glyphs.push(leaf);
    of_parts(&glyphs)
}

/// Two letters of so many parts each: the first names the second, and that one a letter that is empty.
pub fn empty_parts(many: usize) -> Vec<u8> {
    let of = |part: u16| {
        let mut g = be16(&[0xffff, 0, 0, 0, 0]);
        (0..many).for_each(|i| g.extend(be16(&[if i + 1 < many { 0x22 } else { 0x02 }, part, 0])));
        g
    };
    of_parts(&[Vec::new(), of(2), of(3), Vec::new()])
}

/// One letter of so many arches, each far wider than the letter.
pub fn wide(arches: u16) -> Vec<u8> {
    let mut g = be16(&[1, 0, 0, 0, 0, 2 * arches - 1, 0]);
    // On the curve and beside it in turn, all in whole words.
    g.extend((0..2 * arches).map(|i| (i % 2 == 0) as u8));
    (0..2 * arches).for_each(|i| g.extend(be16(&[if i % 4 < 2 { 15_000 } else { -15_000i16 as u16 }])));
    (0..2 * arches).for_each(|i| g.extend(be16(&[if i % 2 == 0 { 29_000 } else { -29_000i16 as u16 }])));
    g.resize(g.len().next_multiple_of(2), 0);
    of_parts(&[Vec::new(), g])
}

/// One letter whose curves all lie on its line, each far wider than the letter.
pub fn level(curves: u16) -> Vec<u8> {
    let mut g = be16(&[1, 0, 0, 0, 0, 2 * curves - 1, 0]);
    // The heights are left out: each is that of the point before.
    g.extend((0..2 * curves).map(|i| 0x20 | (i % 2 == 0) as u8));
    (0..2 * curves).for_each(|i| g.extend(be16(&[if i % 2 == 0 { 29_000 } else { -29_000i16 as u16 }])));
    g.resize(g.len().next_multiple_of(2), 0);
    of_parts(&[Vec::new(), g])
}

/// Ordinary letters, and a map of so many groups before the one that has A, which is gone through each time.
pub fn long_map(groups: u32) -> Vec<u8> {
    let mut cmap = be16(&[0, 1, 3, 10, 0, 12, 13, 0]);
    [16 + 12 * (groups + 1), 0, groups + 1].iter().for_each(|v| cmap.extend(v.to_be_bytes()));
    (0..groups).for_each(|_| cmap.extend([0u8; 12]));
    ['A' as u32, 'A' as u32, 1].iter().for_each(|v| cmap.extend(v.to_be_bytes()));
    let (glyf, loca) = a_box();
    with_map(2, vec![(*b"glyf", glyf), (*b"loca", loca)], cmap)
}

/// An A and an accent for it, with no word on where the accent goes.
pub fn accented() -> Vec<u8> {
    let mut cmap = be16(&[0, 1, 3, 10]);
    for v in [12u32, 12 << 16, 40, 0, 2, 'A' as u32, 'A' as u32, 1, 0x301, 0x301, 1] {
        cmap.extend(v.to_be_bytes());
    }
    let (glyf, loca) = a_box();
    with_map(2, vec![(*b"glyf", glyf), (*b"loca", loca)], cmap)
}

/// Letter 1 is a box.
fn a_box() -> (Vec<u8>, Vec<u8>) {
    let glyf = be16(&[1, 0, 0, 500, 700, 3, 0, 0x0101, 0x0101, 0, 500, 0, (-500i16) as u16, 0, 0, 700, 0]);
    let loca = [0u32, 0, glyf.len() as u32].iter().flat_map(|v| v.to_be_bytes()).collect();
    (glyf, loca)
}

/// A TrueType font of these glyphs.
pub fn of_parts(glyphs: &[Vec<u8>]) -> Vec<u8> {
    let (mut glyf, mut loca) = (Vec::new(), vec![0u32]);
    for g in glyphs {
        glyf.extend(g);
        loca.push(glyf.len() as u32);
    }
    font(glyphs.len() as u16, vec![(*b"glyf", glyf), (*b"loca", loca.iter().flat_map(|v| v.to_be_bytes()).collect())])
}

pub fn index(items: &[Vec<u8>]) -> Vec<u8> {
    let mut out = (items.len() as u16).to_be_bytes().to_vec();
    if items.is_empty() {
        return out;
    }
    out.push(4);
    let mut at = 1u32;
    out.extend(at.to_be_bytes());
    for i in items {
        at += i.len() as u32;
        out.extend(at.to_be_bytes());
    }
    items.iter().for_each(|i| out.extend(i));
    out
}

/// OpenType: a letter calls a subroutine that calls the next `calls` times, nine deep, and the last does `leaf`.
pub fn calls(calls: usize, leaf: &[u8]) -> Vec<u8> {
    let mut subs: Vec<Vec<u8>> = (1..9u8).map(|next| [[next + 32, 29].repeat(calls), vec![11]].concat()).collect();
    subs.push([leaf, &[11]].concat());
    let a = [&[149u8, 149, 21][..], &[32, 29], &[14]].concat();
    of_programs(&[vec![14], a], &subs)
}

/// OpenType: each letter is the next one with the next one as its accent, nine deep, and the last does `leaf`.
pub fn accents(leaf: &[u8]) -> Vec<u8> {
    // In a font without names of its own the letter 2 has the code 33, and so on.
    let of = |next: u8| vec![139, 139, next + 31 + 139, next + 31 + 139, 14];
    let mut letters: Vec<Vec<u8>> = std::iter::once(vec![14]).chain((2..11).map(of)).collect();
    letters.push([leaf, &[14]].concat());
    of_programs(&letters, &[])
}

/// An OpenType font of these letters and subroutines.
pub fn of_programs(letters: &[Vec<u8>], subs: &[Vec<u8>]) -> Vec<u8> {
    with_head(letters, subs, &[])
}

/// One with this too in the dictionary at its head, which is read again for each letter.
pub fn with_head(letters: &[Vec<u8>], subs: &[Vec<u8>], more: &[u8]) -> Vec<u8> {
    let start = [vec![1, 0, 4, 4], index(&[b"A".to_vec()])].concat();
    let rest = [index(&[]), index(subs)].concat();
    let top = |at: u32| index(&[[&[29u8][..], &at.to_be_bytes(), &[17], more].concat()]);
    let at = start.len() + top(0).len() + rest.len();
    font(letters.len() as u16, vec![(*b"CFF ", [start, top(at as u32), rest, index(letters)].concat())])
}

/// OpenType with parts, as Chinese fonts are: letter 1 is of the second part and calls a subroutine of that.
pub fn with_parts(ranges: bool) -> Vec<u8> {
    let number = |v: usize| [&[29u8][..], &(v as u32).to_be_bytes()].concat();
    let start = [vec![1, 0, 4, 4], index(&[b"A".to_vec()])].concat();
    let top = |letters, parts, which, names| index(&[[number(1), number(1), number(0), vec![12, 30], number(names), vec![15], number(letters), vec![17], number(parts), vec![12, 36], number(which), vec![12, 37]].concat()]);
    let head = start.len() + top(0, 0, 0, 0).len() + index(&[]).len() + index(&[]).len();
    // Up, along and back; and that with one more step across for the other part.
    let sub = |across: u8| index(&[vec![149, 239, 5, across, 149, 5, 11]]);
    let letters = index(&[vec![14], vec![149, 149, 21, 32, 10, 14]]);
    let which = if ranges { vec![3, 0, 2, 0, 0, 0, 0, 1, 1, 0, 2] } else { vec![0, 0, 1] };
    // A private dictionary says where its subroutines are, from its own start.
    let private = [number(6), vec![19]].concat();
    let own = |across| [private.clone(), sub(across)].concat();
    let (letters_at, which_at) = (head, head + letters.len());
    let names = vec![0, 0, 1];
    let names_at = which_at + which.len();
    let first = names_at + names.len();
    let second = first + own(0).len();
    let of = |at: usize| [number(private.len()), number(at), vec![18]].concat();
    let parts_at = second + own(0).len();
    let cff = [start, top(letters_at, parts_at, which_at, names_at), index(&[]), index(&[]), letters, which, names, own(189), own(239), index(&[of(first), of(second)])].concat();
    font(2, vec![(*b"CFF ", cff)])
}
