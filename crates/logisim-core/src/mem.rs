//! Memory images for ROM / RAM, in Logisim's `.circ` text format.
//!
//! Logisim stores contents as `addr/data: A D` followed by "v2.0 raw" data:
//! whitespace-separated hex words, with `N*value` for runs (written for runs of 4+),
//! eight tokens per line, and `#` comments.

use std::fmt::Write as _;

const PAGE_BITS: u32 = 12;
const PAGE: usize = 1 << PAGE_BITS;

/// One page of words, stored in the narrowest integer type that holds them.
#[derive(Clone, Debug)]
enum Page {
    W8(Box<[u8]>),
    W16(Box<[u16]>),
    W32(Box<[u32]>),
    W64(Box<[u64]>),
}

impl Page {
    fn for_value(v: u64) -> Page {
        if v <= u8::MAX as u64 {
            Page::W8(vec![0; PAGE].into_boxed_slice())
        } else if v <= u16::MAX as u64 {
            Page::W16(vec![0; PAGE].into_boxed_slice())
        } else if v <= u32::MAX as u64 {
            Page::W32(vec![0; PAGE].into_boxed_slice())
        } else {
            Page::W64(vec![0; PAGE].into_boxed_slice())
        }
    }

    #[inline]
    fn get(&self, i: usize) -> u64 {
        match self {
            Page::W8(p) => p[i] as u64,
            Page::W16(p) => p[i] as u64,
            Page::W32(p) => p[i] as u64,
            Page::W64(p) => p[i],
        }
    }

    fn set(&mut self, i: usize, v: u64) {
        let fits = match self {
            Page::W8(p) if v <= u8::MAX as u64 => {
                p[i] = v as u8;
                true
            }
            Page::W16(p) if v <= u16::MAX as u64 => {
                p[i] = v as u16;
                true
            }
            Page::W32(p) if v <= u32::MAX as u64 => {
                p[i] = v as u32;
                true
            }
            Page::W64(p) => {
                p[i] = v;
                true
            }
            _ => false,
        };
        if !fits {
            // widen the page to hold the new value
            let mut wide = Page::for_value(v);
            for k in 0..PAGE {
                let old = self.get(k);
                wide.set(k, old);
            }
            wide.set(i, v);
            *self = wide;
        }
    }

    fn is_zero(&self) -> bool {
        (0..PAGE).all(|k| self.get(k) == 0)
    }
}

/// Memory image: pages of 4096 words, allocated only where something is stored,
/// each in the narrowest type that fits (so an 8-bit RAM takes one byte per word).
#[derive(Clone, Debug, Default)]
pub struct MemImage {
    pages: Vec<Option<Page>>,
}

impl PartialEq for MemImage {
    fn eq(&self, other: &Self) -> bool {
        let n = self.len().max(other.len());
        (0..n).all(|a| self.get(a) == other.get(a))
    }
}
impl Eq for MemImage {}

impl MemImage {
    /// Image holding `words` from address 0.
    pub fn from_words(words: &[u64]) -> MemImage {
        let mut m = MemImage::default();
        for (a, &v) in words.iter().enumerate() {
            m.set(a as u64, v);
        }
        m
    }

    #[inline]
    pub fn get(&self, addr: u64) -> u64 {
        let pg = (addr >> PAGE_BITS) as usize;
        match self.pages.get(pg) {
            Some(Some(p)) => p.get(addr as usize & (PAGE - 1)),
            _ => 0,
        }
    }

    pub fn set(&mut self, addr: u64, v: u64) {
        let pg = (addr >> PAGE_BITS) as usize;
        if pg >= self.pages.len() {
            if v == 0 {
                return;
            }
            self.pages.resize(pg + 1, None);
        }
        match &mut self.pages[pg] {
            Some(p) => p.set(addr as usize & (PAGE - 1), v),
            slot @ None => {
                if v != 0 {
                    let mut p = Page::for_value(v);
                    p.set(addr as usize & (PAGE - 1), v);
                    *slot = Some(p);
                }
            }
        }
    }

    /// One past the highest non-zero word (0 for an empty image).
    pub fn len(&self) -> u64 {
        for (pg, p) in self.pages.iter().enumerate().rev() {
            if let Some(p) = p {
                for k in (0..PAGE).rev() {
                    if p.get(k) != 0 {
                        return ((pg << PAGE_BITS) + k + 1) as u64;
                    }
                }
            }
        }
        0
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Non-zero words as (address, value), in address order.
    pub fn iter_nonzero(&self) -> impl Iterator<Item = (u64, u64)> + '_ {
        self.pages.iter().enumerate().flat_map(|(pg, p)| {
            p.iter().flat_map(move |p| {
                (0..PAGE).filter_map(move |k| {
                    let v = p.get(k);
                    (v != 0).then_some((((pg << PAGE_BITS) + k) as u64, v))
                })
            })
        })
    }

    /// Release pages that hold only zeros.
    pub fn trim(&mut self) {
        for p in &mut self.pages {
            if p.as_ref().is_some_and(|p| p.is_zero()) {
                *p = None;
            }
        }
        while matches!(self.pages.last(), Some(None)) {
            self.pages.pop();
        }
        self.pages.shrink_to_fit();
    }

    /// Bytes of memory the stored pages use (for diagnostics).
    pub fn heap_bytes(&self) -> usize {
        self.pages.capacity() * std::mem::size_of::<Option<Page>>()
            + self
                .pages
                .iter()
                .flatten()
                .map(|p| match p {
                    Page::W8(_) => PAGE,
                    Page::W16(_) => PAGE * 2,
                    Page::W32(_) => PAGE * 4,
                    Page::W64(_) => PAGE * 8,
                })
                .sum::<usize>()
    }

    /// Parse "v2.0 raw" data (the part after the `addr/data:` header).
    pub fn parse_raw(src: &str, data_width: u8) -> Result<MemImage, String> {
        let mask = crate::value::mask(data_width);
        let mut out = MemImage::default();
        let mut addr: u64 = 0;
        for line in src.lines() {
            let line = line.split('#').next().unwrap_or("");
            let line = line.trim();
            if line.is_empty() || line == "v2.0 raw" || line.starts_with("addr/data:") {
                continue;
            }
            for tok in line.split_whitespace() {
                let (count, val) = match tok.split_once('*') {
                    Some((n, v)) => (
                        n.parse::<u64>()
                            .map_err(|_| format!("bad run length in {tok:?}"))?,
                        v,
                    ),
                    None => (1, tok),
                };
                let val = val.trim_start_matches("0x").trim_start_matches("0X");
                let v = u64::from_str_radix(val, 16)
                    .map_err(|_| format!("bad hex word {tok:?}"))?
                    & mask;
                if count > (1 << 26) {
                    return Err("memory image too large".into());
                }
                for _ in 0..count {
                    out.set(addr, v);
                    addr += 1;
                }
            }
        }
        out.trim();
        Ok(out)
    }

    /// Parse a full Logisim contents attribute (`addr/data: A D\n...`).
    pub fn parse_attr(s: &str) -> Option<(u8, u8, MemImage)> {
        let (first, rest) = s.split_once('\n').unwrap_or((s, ""));
        let mut t = first.split_whitespace();
        if t.next()? != "addr/data:" {
            return None;
        }
        let a: u8 = t.next()?.parse().ok()?;
        let d: u8 = t.next()?.parse().ok()?;
        let img = MemImage::parse_raw(rest, d).ok()?;
        Some((a, d, img))
    }

    /// Write "v2.0 raw" data exactly as Logisim does (runs of 4+ compressed, 8 per line).
    pub fn to_raw(&self) -> String {
        let mut s = String::new();
        let end = self.len();
        let mut tokens = 0;
        let mut i = 0u64;
        while i < end {
            let v = self.get(i);
            let mut j = i + 1;
            while j < end && self.get(j) == v {
                j += 1;
            }
            let run = j - i;
            if tokens > 0 {
                s.push(if tokens % 8 == 0 { '\n' } else { ' ' });
            }
            if run >= 4 {
                let _ = write!(s, "{run}*{v:x}");
                i = j;
            } else {
                let _ = write!(s, "{v:x}");
                i += 1;
            }
            tokens += 1;
        }
        if tokens > 0 {
            s.push('\n');
        }
        s
    }

    pub fn to_attr(&self, addr_width: u8, data_width: u8) -> String {
        format!("addr/data: {addr_width} {data_width}\n{}", self.to_raw())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_round_trip() {
        let img = MemImage::parse_raw("1 2 3 4*ff\n0 0 0 0 0 7 # comment\n", 8).unwrap();
        assert_eq!(img.get(0), 1);
        assert_eq!(img.get(3), 0xff);
        assert_eq!(img.get(6), 0xff);
        assert_eq!(img.get(12), 7);
        assert_eq!(img.get(1000), 0);
        let s = img.to_raw();
        assert_eq!(s, "1 2 3 4*ff 5*0 7\n");
        assert_eq!(MemImage::parse_raw(&s, 8).unwrap(), img);
        let (a, d, i2) = MemImage::parse_attr(&img.to_attr(8, 8)).unwrap();
        assert_eq!((a, d), (8, 8));
        assert_eq!(i2, img);
    }

    #[test]
    fn sparse_pages_and_widening() {
        let mut m = MemImage::default();
        m.set((1 << 24) - 1, 0x5a);
        assert_eq!(m.get((1 << 24) - 1), 0x5a);
        assert_eq!(m.len(), 1 << 24);
        // one 8-bit page plus the page table
        assert!(m.heap_bytes() < 300_000, "{}", m.heap_bytes());
        m.set(3, 0x1234_5678_9abc);
        assert_eq!(m.get(3), 0x1234_5678_9abc);
        m.set(3, 0);
        m.set((1 << 24) - 1, 0);
        m.trim();
        assert!(m.is_empty());
        assert_eq!(m, MemImage::default());
    }
}
