//! Which characters a font has: the `cmap` table of an OpenType font, read as ranges of code
//! points. Formats 4 and 12 are read, the two that text fonts use. The bytes come from font files
//! anybody can install, so every offset and count is checked and the work is bounded by the size
//! of the table and the number of code points, whatever its fields say.

/// Largest `cmap` table read. Those of fonts with all Chinese characters are below 1 MB.
pub const MAX_CMAP: usize = 4 << 20;
const LAST: u32 = 0x10_FFFF;

/// The code points a font has a glyph for: ascending ranges, both ends included, no two of them
/// touching.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Coverage(Vec<(u32, u32)>);

impl Coverage {
    /// Adds `start..=end`. Ranges come in ascending order: of one that goes back only what is
    /// behind the last one counts, and one that is upside down adds nothing.
    fn push(&mut self, start: u32, end: u32) {
        let end = end.min(LAST);
        match self.0.last_mut() {
            Some(last) if start <= last.1.saturating_add(1) => last.1 = last.1.max(end),
            _ if start <= end => self.0.push((start, end)),
            _ => {}
        }
    }

    pub fn has(&self, c: char) -> bool {
        let c = c as u32;
        let at = self.0.partition_point(|&(_, end)| end < c);
        self.0.get(at).is_some_and(|&(start, _)| start <= c)
    }

    /// How many code points it has.
    pub fn count(&self) -> u32 {
        self.0.iter().map(|&(a, b)| b - a + 1).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The number of ranges, 8 bytes each in memory.
    pub fn ranges(&self) -> usize {
        self.0.len()
    }

    #[cfg(test)]
    pub fn of(chars: &str) -> Self {
        let mut all: Vec<u32> = chars.chars().map(|c| c as u32).collect();
        all.sort_unstable();
        let mut out = Self::default();
        for c in all {
            out.push(c, c);
        }
        out
    }
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    b.get(at..at.checked_add(2)?).map(|s| u16::from_be_bytes([s[0], s[1]]))
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at.checked_add(4)?).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

/// The characters of a `cmap` table: from its full Unicode subtable, else the one for the first
/// 65,536 code points. `None` when there is neither or both are damaged. Symbol fonts, which put
/// their pictures on private code points, have neither.
pub fn parse(table: &[u8]) -> Option<Coverage> {
    let count = be16(table, 2)? as usize;
    let mut subtables: Vec<(u8, u32)> = (0..count)
        .map_while(|i| Some((be16(table, 4 + 8 * i)?, be16(table, 6 + 8 * i)?, be32(table, 8 + 8 * i)?)))
        .filter_map(|(platform, encoding, offset)| match (platform, encoding) {
            (3, 10) | (0, 4 | 6) => Some((0, offset)),
            (3, 1) | (0, 0..=3) => Some((1, offset)),
            _ => None,
        })
        .collect();
    subtables.sort_unstable();
    // Several records may name one subtable; a damaged one is not read again for each of them.
    subtables.dedup_by_key(|s| s.1);
    subtables.into_iter().take(4).find_map(|(_, offset)| subtable(table.get(offset as usize..)?).filter(|c| !c.is_empty())).map(|mut c| {
        c.0.shrink_to_fit();
        c
    })
}

fn subtable(t: &[u8]) -> Option<Coverage> {
    match be16(t, 0)? {
        4 => format4(t).map(|(c, _)| c),
        12 => format12(t),
        _ => None,
    }
}

/// Segments of 16-bit code points. The length field is not used: it is too small for large tables
/// and real fonts have it wrong. Also returns how many glyphs were looked up.
fn format4(t: &[u8]) -> Option<(Coverage, u32)> {
    let size = (be16(t, 6)? & !1) as usize;
    let (ends, starts, deltas, offsets) = (14, 16 + size, 16 + 2 * size, 16 + 3 * size);
    let mut out = Coverage::default();
    // The first code point not looked at yet. Segments that go back are cut to it, so that no more
    // than 65,536 glyphs are looked up.
    let (mut next, mut looked_up) = (0u32, 0u32);
    for at in (0..size).step_by(2) {
        let (end, start) = (be16(t, ends + at)? as u32, be16(t, starts + at)?);
        let (delta, offset) = (be16(t, deltas + at)?, be16(t, offsets + at)? as usize);
        for c in (start as u32).max(next)..=end.min(0xFFFE) {
            looked_up += 1;
            let glyph = if offset == 0 {
                (c as u16).wrapping_add(delta)
            } else {
                match be16(t, offsets + at + offset + 2 * (c - start as u32) as usize) {
                    Some(g) if g != 0 => g.wrapping_add(delta),
                    _ => 0,
                }
            };
            if glyph != 0 {
                out.push(c, c);
            }
        }
        next = next.max(end + 1);
    }
    Some((out, looked_up))
}

/// Groups of code points with 32 bits.
fn format12(t: &[u8]) -> Option<Coverage> {
    let count = be32(t, 12)? as usize;
    let groups = t.get(16..16usize.checked_add(count.checked_mul(12)?)?)?;
    let mut out = Coverage::default();
    for g in groups.as_chunks::<12>().0 {
        let (start, end, glyph) = (be32(g, 0)?, be32(g, 4)?, be32(g, 8)?);
        // Glyph 0 is the box for a missing character.
        out.push(start.saturating_add((glyph == 0) as u32), end);
    }
    Some(out)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn bytes16(v: &[u16]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_be_bytes()).collect()
    }

    /// A `cmap` table with `(platform, encoding, subtable)` records.
    pub fn table(subtables: &[(u16, u16, Vec<u8>)]) -> Vec<u8> {
        let mut out = bytes16(&[0, subtables.len() as u16]);
        let mut at = 4 + 8 * subtables.len();
        for (platform, encoding, data) in subtables {
            out.extend(bytes16(&[*platform, *encoding]));
            out.extend((at as u32).to_be_bytes());
            at += data.len();
        }
        out.extend(subtables.iter().flat_map(|s| s.2.clone()));
        out
    }

    /// Format 4 from `(start, end, delta, offset)` segments and a glyph array.
    pub fn four(segments: &[(u16, u16, u16, u16)], glyphs: &[u16]) -> Vec<u8> {
        let mut v = vec![4, 0, 0, 2 * segments.len() as u16, 0, 0, 0];
        v.extend(segments.iter().map(|s| s.1));
        v.push(0);
        v.extend(segments.iter().map(|s| s.0));
        v.extend(segments.iter().map(|s| s.2));
        v.extend(segments.iter().map(|s| s.3));
        v.extend(glyphs);
        bytes16(&v)
    }

    /// Format 12 from `(start, end, first glyph)` groups.
    pub fn twelve(groups: &[(u32, u32, u32)]) -> Vec<u8> {
        let mut out = bytes16(&[12, 0]);
        for v in [16 + 12 * groups.len() as u32, 0, groups.len() as u32] {
            out.extend(v.to_be_bytes());
        }
        out.extend(groups.iter().flat_map(|g| [g.0, g.1, g.2]).flat_map(u32::to_be_bytes));
        out
    }

    fn has(c: &Coverage, chars: &str) -> String {
        chars.chars().filter(|&ch| c.has(ch)).collect()
    }

    #[test]
    fn reads_format_4() {
        // A-C by delta; a-d through the glyph array, where c has glyph 0; the closing segment.
        let t = table(&[(3, 1, four(&[(0x41, 0x43, 1, 0), (0x61, 0x64, 3, 4), (0xFFFF, 0xFFFF, 5, 0)], &[7, 8, 0, 9]))]);
        let c = parse(&t).unwrap();
        assert_eq!((has(&c, "@ABCD`abcde\u{ffff}").as_str(), c.count(), c.ranges()), ("ABCabd", 6, 3));
        // A delta that leads to glyph 0, straight and through the array.
        let c = parse(&table(&[(3, 1, four(&[(0x41, 0x43, 0u16.wrapping_sub(0x42), 0), (0x61, 0x62, 0xFFF9, 2)], &[7, 8]))])).unwrap();
        assert_eq!(has(&c, "ABCab"), "ACb");
        // A glyph array that is cut short: what is in it.
        let c = parse(&table(&[(0, 3, four(&[(0x61, 0x64, 0, 2)], &[7, 8]))])).unwrap();
        assert_eq!(has(&c, "abcd"), "ab");
    }

    #[test]
    fn reads_format_12() {
        let c = parse(&table(&[(3, 10, twelve(&[(0x4E00, 0x4E05, 0), (0x4E06, 0x4E07, 9), (0x2_0000, 0x2_0001, 20)]))])).unwrap();
        assert_eq!(has(&c, "\u{4dff}\u{4e00}\u{4e01}\u{4e07}\u{4e08}\u{1ffff}\u{20000}\u{20001}\u{20002}"), "\u{4e01}\u{4e07}\u{20000}\u{20001}");
        assert_eq!((c.count(), c.ranges()), (9, 2));
        // An end beyond Unicode, a group that is upside down, one that goes back.
        let c = parse(&table(&[(0, 4, twelve(&[(0x50, 0x52, 1), (0x40, 0x51, 1), (0x70, 0x60, 1), (0x10_FFFE, u32::MAX, 1)]))])).unwrap();
        assert_eq!((c.count(), c.ranges()), (5, 2));
        assert!(!c.has('A') && c.has('\u{10ffff}'));
    }

    #[test]
    fn prefers_the_full_table_and_skips_others() {
        let (small, full) = (four(&[(0x41, 0x41, 1, 0)], &[]), twelve(&[(0x41, 0x42, 1)]));
        assert_eq!(parse(&table(&[(3, 1, small.clone()), (3, 10, full.clone())])).unwrap().count(), 2);
        // A damaged or empty full table: the small one.
        for bad in [full[..20].to_vec(), twelve(&[]), bytes16(&[13, 0])] {
            assert_eq!(parse(&table(&[(3, 1, small.clone()), (3, 10, bad)])).unwrap().count(), 1);
        }
        // A symbol font, a Mac Roman table, an unknown format, no table.
        assert_eq!(parse(&table(&[(3, 0, small.clone()), (1, 0, small.clone())])), None);
        assert_eq!(parse(&table(&[(3, 1, bytes16(&[6, 0, 0]))])), None);
        assert_eq!(parse(&table(&[])), None);
    }

    /// Cut short at any place, or with a count or an offset that is far too large: no panic, and
    /// never a character that is not in the whole table.
    #[test]
    fn damaged_tables_are_refused() {
        let whole = table(&[(3, 1, four(&[(0x41, 0x43, 1, 0), (0x61, 0x64, 0, 2)], &[7, 8, 0, 9])), (3, 10, twelve(&[(0x41, 0x44, 1), (0x61, 0x64, 5)]))]);
        for n in 0..whole.len() {
            if let Some(c) = parse(&whole[..n]) {
                assert_eq!(has(&c, "@EFGHe\u{4e00}"), "", "{n}");
            }
        }
        let mut huge = twelve(&[(0x41, 0x44, 1)]);
        huge[12..16].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(parse(&table(&[(3, 10, huge)])), None, "four thousand million groups");
        let mut far = table(&[(3, 10, twelve(&[(0x41, 0x44, 1)]))]);
        far[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(parse(&far), None, "an offset beyond the end");
        let mut many = four(&[(0x41, 0x43, 1, 0)], &[]);
        many[6..8].copy_from_slice(&u16::MAX.to_be_bytes());
        assert_eq!(parse(&table(&[(3, 1, many)])), None, "more segments than bytes");
        assert_eq!(parse(&[]), None);
    }

    /// 8,000 segments that each claim every code point are 65,535 look-ups, not 500 million.
    #[test]
    fn overlapping_segments_are_looked_up_once() {
        let (c, looked_up) = format4(&four(&[(0, 0xFFFF, 1, 0); 8000], &[])).unwrap();
        assert_eq!((c.count(), c.ranges(), looked_up), (0xFFFF, 1, 0xFFFF));
        // The later segment gives only what the first did not reach.
        let c = parse(&table(&[(3, 1, four(&[(0x41, 0x43, 0u16.wrapping_sub(0x42), 0), (0x41, 0x45, 1, 0)], &[]))])).unwrap();
        assert_eq!(has(&c, "ABCDE"), "ACDE");
    }
}
