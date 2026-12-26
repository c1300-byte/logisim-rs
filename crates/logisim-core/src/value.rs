//! Four-state, multi-bit signal values (up to 64 bits).
//!
//! Each bit is one of:
//! * `0` / `1` – a driven logic level
//! * `Z` – floating / not driven (Logisim draws these blue, "U")
//! * `X` – error / conflict (Logisim draws these red, "E")

use std::fmt;

pub const MAX_WIDTH: u8 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum Bit {
    Zero = 0,
    One = 1,
    #[default]
    Z = 2,
    X = 3,
}

impl Bit {
    pub fn from_bool(b: bool) -> Bit {
        if b {
            Bit::One
        } else {
            Bit::Zero
        }
    }
    /// Resolve two drivers on the same net.
    #[inline]
    pub fn combine(self, o: Bit) -> Bit {
        match (self, o) {
            (Bit::Z, b) | (b, Bit::Z) => b,
            (a, b) if a == b => a,
            _ => Bit::X,
        }
    }
    pub fn is_defined(self) -> bool {
        matches!(self, Bit::Zero | Bit::One)
    }
    pub fn as_char(self) -> char {
        match self {
            Bit::Zero => '0',
            Bit::One => '1',
            Bit::Z => 'U',
            Bit::X => 'E',
        }
    }
}

#[inline]
pub fn mask(width: u8) -> u64 {
    if width >= 64 {
        u64::MAX
    } else {
        (1u64 << width) - 1
    }
}

/// A bus value. Invariant: `val`, `z` and `x` are disjoint and confined to `mask(width)`.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Value {
    pub width: u8,
    pub val: u64,
    pub z: u64,
    pub x: u64,
}

impl Default for Value {
    fn default() -> Self {
        Value::floating(1)
    }
}

impl Value {
    pub fn from_u64(width: u8, v: u64) -> Value {
        Value {
            width,
            val: v & mask(width),
            z: 0,
            x: 0,
        }
    }
    pub fn zero(width: u8) -> Value {
        Value::from_u64(width, 0)
    }
    pub fn floating(width: u8) -> Value {
        Value {
            width,
            val: 0,
            z: mask(width),
            x: 0,
        }
    }
    pub fn error(width: u8) -> Value {
        Value {
            width,
            val: 0,
            z: 0,
            x: mask(width),
        }
    }
    pub fn from_bit(b: Bit) -> Value {
        let mut v = Value::floating(1);
        v.set_bit(0, b);
        v
    }
    pub fn from_bool(b: bool) -> Value {
        Value::from_u64(1, b as u64)
    }

    #[inline]
    pub fn mask(&self) -> u64 {
        mask(self.width)
    }
    /// Bits that are driven 0 or 1.
    #[inline]
    pub fn defined(&self) -> u64 {
        self.mask() & !(self.z | self.x)
    }
    pub fn is_fully_defined(&self) -> bool {
        self.z == 0 && self.x == 0
    }
    pub fn is_fully_floating(&self) -> bool {
        self.z == self.mask()
    }
    pub fn has_error(&self) -> bool {
        self.x != 0
    }
    /// The integer value, if every bit is 0 or 1.
    pub fn to_u64(&self) -> Option<u64> {
        self.is_fully_defined().then_some(self.val)
    }

    pub fn bit(&self, i: u8) -> Bit {
        let m = 1u64 << i;
        if self.x & m != 0 {
            Bit::X
        } else if self.z & m != 0 {
            Bit::Z
        } else if self.val & m != 0 {
            Bit::One
        } else {
            Bit::Zero
        }
    }
    pub fn set_bit(&mut self, i: u8, b: Bit) {
        let m = 1u64 << i;
        self.val &= !m;
        self.z &= !m;
        self.x &= !m;
        match b {
            Bit::Zero => {}
            Bit::One => self.val |= m,
            Bit::Z => self.z |= m,
            Bit::X => self.x |= m,
        }
    }

    /// Resize, padding with floating bits.
    pub fn resize(&self, width: u8) -> Value {
        let m = mask(width);
        let pad = m & !self.mask();
        Value {
            width,
            val: self.val & m,
            z: (self.z & m) | pad,
            x: self.x & m,
        }
    }

    // ---- gate algebra (floating inputs count as errors, as in Logisim) ----

    fn zeros(&self) -> u64 {
        self.defined() & !self.val
    }
    fn ones(&self) -> u64 {
        self.defined() & self.val
    }
    fn build(width: u8, ones: u64, zeros: u64) -> Value {
        let m = mask(width);
        Value {
            width,
            val: ones & m,
            z: 0,
            x: m & !(ones | zeros),
        }
    }

    pub fn and(&self, o: &Value) -> Value {
        Value::build(self.width, self.ones() & o.ones(), self.zeros() | o.zeros())
    }
    pub fn or(&self, o: &Value) -> Value {
        Value::build(self.width, self.ones() | o.ones(), self.zeros() & o.zeros())
    }
    pub fn xor(&self, o: &Value) -> Value {
        let d = self.defined() & o.defined();
        let v = self.val ^ o.val;
        Value::build(self.width, v & d, !v & d)
    }
    pub fn not(&self) -> Value {
        Value::build(self.width, self.zeros(), self.ones())
    }
    /// Buffer: pass defined bits, turn floating bits into errors.
    pub fn buffered(&self) -> Value {
        Value::build(self.width, self.ones(), self.zeros())
    }

    /// Parse Logisim-style constants: `0x1f`, `0b101`, `-3`, `42`.
    pub fn parse_int(s: &str) -> Option<u64> {
        let s = s.trim();
        if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
            u64::from_str_radix(h, 16).ok()
        } else if let Some(b) = s.strip_prefix("0b") {
            u64::from_str_radix(b, 2).ok()
        } else if let Some(o) = s.strip_prefix("0o") {
            u64::from_str_radix(o, 8).ok()
        } else if let Some(n) = s.strip_prefix('-') {
            n.parse::<u64>().ok().map(|v| v.wrapping_neg())
        } else {
            s.parse::<u64>().ok()
        }
    }

    pub fn to_bin_string(&self) -> String {
        (0..self.width)
            .rev()
            .map(|i| self.bit(i).as_char())
            .collect()
    }
    pub fn to_hex_string(&self) -> String {
        let digits = (self.width as usize).div_ceil(4);
        (0..digits)
            .rev()
            .map(|d| {
                let lo = (d * 4) as u8;
                let hi = (lo + 4).min(self.width);
                let m = mask(hi - lo) << lo;
                if self.x & m != 0 {
                    'E'
                } else if self.z & m != 0 {
                    'U'
                } else {
                    std::char::from_digit(((self.val & m) >> lo) as u32, 16).unwrap()
                }
            })
            .collect()
    }
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}'b{}", self.width, self.to_bin_string())
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.width <= 8 {
            write!(f, "{}", self.to_bin_string())
        } else {
            write!(f, "0x{}", self.to_hex_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_algebra() {
        let one = Value::from_bool(true);
        let zero = Value::from_bool(false);
        let fl = Value::floating(1);
        assert_eq!(one.and(&zero), zero);
        assert_eq!(fl.and(&zero), zero, "0 dominates AND");
        assert!(fl.and(&one).has_error());
        assert_eq!(fl.or(&one), one, "1 dominates OR");
        assert!(fl.xor(&one).has_error());
        assert_eq!(Value::from_u64(4, 0b1010).not(), Value::from_u64(4, 0b0101));
    }

    #[test]
    fn combine_and_format() {
        assert_eq!(Bit::Z.combine(Bit::One), Bit::One);
        assert_eq!(Bit::Zero.combine(Bit::One), Bit::X);
        let mut v = Value::from_u64(12, 0xabc);
        assert_eq!(v.to_hex_string(), "abc");
        v.set_bit(4, Bit::Z);
        assert_eq!(v.to_hex_string(), "aUc");
        assert_eq!(Value::parse_int("0x1F"), Some(31));
        assert_eq!(Value::parse_int("-1").map(|v| v & 0xff), Some(0xff));
    }
}
