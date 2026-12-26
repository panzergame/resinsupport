//! Layers as bytes, for handing a job from the browser's worker to its page and back. A run is
//! 4 bytes, its length in the upper 24 bits and its grey in the lowest: not the smallest, but a job has
//! millions of runs, and packing them must not hold the page. Not a file format: both ends are the
//! same build.

use crate::{Layer, Run};

/// The shortest run whose length doesn't fit: 0 stands for it, and it follows the others.
const LONG: u64 = 1 << 24;

/// Append `layer`; [`Reader::layer`] reads it.
pub fn write_layer(layer: &Layer, out: &mut Vec<u8>) {
    for v in [layer.z, layer.exposure, layer.light_off] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    write_number(layer.lit, out);
    write_number(layer.runs.len() as u64, out);
    let pack = |r: &Run| if r.len < LONG { (r.len as u32) << 8 | u32::from(r.grey) } else { 0 };
    let start = out.len();
    out.resize(start + layer.runs.len() * 4, 0);
    if let Some(packed) = out.get_mut(start..) {
        for (to, r) in packed.as_chunks_mut::<4>().0.iter_mut().zip(&layer.runs) {
            *to = pack(r).to_le_bytes();
        }
    }
    // One without length would read as a long one.
    for r in layer.runs.iter().filter(|r| pack(r) == 0) {
        write_number(r.len, out);
        out.push(r.grey);
    }
}

/// Append `v` as LEB128: 7 bits a byte, the lowest first.
pub fn write_number(mut v: u64, out: &mut Vec<u8>) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// Append `bytes` after their length.
pub fn write_bytes(bytes: &[u8], out: &mut Vec<u8>) {
    write_number(bytes.len() as u64, out);
    out.extend_from_slice(bytes);
}

/// Reads what the functions here wrote; none past the end, or on what they can't have written.
pub struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader(bytes)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn byte(&mut self) -> Option<u8> {
        let (first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(*first)
    }

    pub fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (first, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*first)
    }

    pub fn number(&mut self) -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..u64::BITS).step_by(7) {
            let b = self.byte()?;
            let bits = u64::from(b & 0x7F);
            if (bits << shift) >> shift != bits {
                return None;
            }
            v |= bits << shift;
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }

    /// What [`write_bytes`] wrote.
    pub fn bytes(&mut self) -> Option<&'a [u8]> {
        let len = usize::try_from(self.number()?).ok()?;
        let (bytes, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(bytes)
    }

    /// A count of things of at least `size` bytes each: never more than the bytes left can hold, so
    /// it is safe to reserve room for.
    pub fn count(&mut self, size: usize) -> Option<usize> {
        usize::try_from(self.number()?).ok().filter(|n| n.checked_mul(size).is_some_and(|b| b <= self.0.len()))
    }

    pub fn layer(&mut self) -> Option<Layer> {
        let mut float = || self.array().map(f32::from_le_bytes);
        let (z, exposure, light_off) = (float()?, float()?, float()?);
        let lit = self.number()?;
        let count = self.count(4)?;
        let (packed, rest) = self.0.split_at_checked(count * 4)?;
        self.0 = rest;
        let mut runs: Vec<Run> =
            packed.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).map(|v| Run { len: u64::from(v >> 8), grey: v as u8 }).collect();
        for r in runs.iter_mut().filter(|r| (r.len, r.grey) == (0, 0)) {
            *r = Run { len: self.number()?, grey: self.byte()? };
        }
        Some(Layer { runs, z, exposure, light_off, lit })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layer_reads_back_and_a_cut_one_does_not() {
        let run = |len, grey| Run { len, grey };
        let layer = Layer {
            runs: vec![run(1, 0), run(127, 255), run((1 << 24) - 1, 3), run(1 << 24, 9), run(0, 0), run(0, 7), run(u64::MAX, 255)],
            z: 0.05,
            exposure: 30.0,
            light_off: 1.5,
            lit: 1 << 40,
        };
        let mut bytes = Vec::new();
        write_layer(&layer, &mut bytes);
        let mut r = Reader::new(&bytes);
        assert_eq!(r.layer(), Some(layer));
        assert!(r.is_empty());
        for cut in 0..bytes.len() {
            assert_eq!(Reader::new(&bytes[..cut]).layer(), None, "{cut}");
        }
    }

    #[test]
    fn hostile_numbers_are_refused() {
        // More than 64 bits, and a count no input of this size can hold.
        assert_eq!(Reader::new(&[0xFF; 12]).number(), None);
        assert_eq!(Reader::new(&[0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x02]).number(), None);
        let mut huge = Vec::new();
        write_number(u64::MAX, &mut huge);
        assert_eq!(Reader::new(&huge).number(), Some(u64::MAX));
        assert_eq!(Reader::new(&huge).count(1), None);
        assert_eq!(Reader::new(&huge).bytes(), None);
    }
}
