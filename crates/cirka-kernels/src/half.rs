//! f16 and bf16 conversion (19-dense-simd.md §6.1, §6.2).
//!
//! Every narrowing conversion rounds to nearest, ties to even, handles the
//! subnormal range of the target, overflows to infinity and turns NaN into a
//! quiet NaN that keeps its sign and the top bits of its payload (the same
//! as the F16C `vcvtps2ph` instruction). Widening conversions are exact.
//! `Float` (f64) values are rounded directly, without passing through f32,
//! to avoid a double rounding.

/// The shape of a narrow binary floating-point format.
struct Narrow {
    /// Bits of the stored fraction.
    frac_bits: u32,
    /// Exponent bias.
    bias: i32,
    /// Smallest exponent of a normal number.
    emin: i32,
    /// Largest exponent of a finite number.
    emax: i32,
}

const F16: Narrow = Narrow {
    frac_bits: 10,
    bias: 15,
    emin: -14,
    emax: 15,
};

const BF16: Narrow = Narrow {
    frac_bits: 7,
    bias: 127,
    emin: -126,
    emax: 127,
};

/// Rounds the positive finite value `m * 2^(e - mbits)` to the format `t`
/// and returns its bits without the sign. `m` has its top bit at position
/// `mbits` (23 for f32, 52 for f64) and `e` is the unbiased exponent.
fn narrow_magnitude(t: &Narrow, e: i32, m: u64, mbits: u32) -> u16 {
    let inf = ((t.emax + t.bias + 1) as u32) << t.frac_bits;
    if e > t.emax {
        return inf as u16;
    }
    let normal = e >= t.emin;
    // Bits dropped from `m`: the difference of the fraction widths, plus one
    // more for every power of two below the smallest normal number.
    let shift = if normal {
        mbits - t.frac_bits
    } else {
        mbits - t.frac_bits + (t.emin - e) as u32
    };
    if shift > mbits + 1 {
        // Below half of the smallest subnormal number.
        return 0;
    }
    let mut q = m >> shift;
    let rem = m & ((1u64 << shift) - 1);
    let half = 1u64 << (shift - 1);
    if rem > half || (rem == half && (q & 1) == 1) {
        q += 1;
    }
    let bits = if normal {
        // `q` holds the implicit bit; a carry out of the fraction raises the
        // exponent, and the largest exponent turns into infinity.
        (((e + t.bias) as u32) << t.frac_bits) + (q as u32 - (1u32 << t.frac_bits))
    } else {
        q as u32
    };
    if bits >= inf { inf as u16 } else { bits as u16 }
}

/// Rounds an f32 to f16 (§6.1): nearest even, 65520 and above is infinity,
/// subnormals are rounded (2^-25 exactly gives 0, anything larger 0x0001),
/// NaN stays NaN.
pub fn f32_to_f16_bits(x: f32) -> u16 {
    let b = x.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let exp = ((b >> 23) & 0xff) as i32;
    let frac = b & 0x7f_ffff;
    if exp == 0xff {
        if frac == 0 {
            return sign | 0x7c00;
        }
        return sign | 0x7e00 | (frac >> 13) as u16;
    }
    if exp == 0 {
        // Zero, or an f32 subnormal (far below the smallest f16 subnormal).
        return sign;
    }
    sign | narrow_magnitude(&F16, exp - 127, u64::from(frac | 0x80_0000), 23)
}

/// Rounds a `Float` (f64) to f16 directly (§6.2), with the rounding of
/// [`f32_to_f16_bits`].
pub fn f64_to_f16_bits(x: f64) -> u16 {
    let b = x.to_bits();
    let sign = ((b >> 48) & 0x8000) as u16;
    let exp = ((b >> 52) & 0x7ff) as i32;
    let frac = b & 0xf_ffff_ffff_ffff;
    if exp == 0x7ff {
        if frac == 0 {
            return sign | 0x7c00;
        }
        return sign | 0x7e00 | (frac >> 42) as u16;
    }
    if exp == 0 {
        return sign;
    }
    sign | narrow_magnitude(&F16, exp - 1023, frac | (1u64 << 52), 52)
}

/// Widens f16 bits to f32. Exact. A NaN becomes a quiet NaN with the same
/// sign and payload, as `vcvtph2ps` does.
pub fn f16_bits_to_f32(h: u16) -> f32 {
    let sign = (u32::from(h) & 0x8000) << 16;
    let exp = u32::from((h >> 10) & 0x1f);
    let frac = u32::from(h & 0x3ff);
    if exp == 0 {
        if frac == 0 {
            return f32::from_bits(sign);
        }
        // frac * 2^-24: both factors are exact in f32.
        let v = (frac as f32) * (1.0 / 16_777_216.0);
        return f32::from_bits(v.to_bits() | sign);
    }
    if exp == 31 {
        let quiet = if frac == 0 { 0 } else { 0x0040_0000 };
        return f32::from_bits(sign | 0x7f80_0000 | quiet | (frac << 13));
    }
    f32::from_bits(sign | ((exp + 112) << 23) | (frac << 13))
}

/// Widens f16 bits to a `Float`. Exact.
pub fn f16_bits_to_f64(h: u16) -> f64 {
    f64::from(f16_bits_to_f32(h))
}

/// Rounds an f32 to bf16 (§6.1): `(u + 0x7fff + ((u >> 16) & 1)) >> 16`,
/// which is nearest even and also rounds the f32 subnormals. A NaN becomes
/// `(u >> 16) | 0x40`.
pub fn f32_to_bf16_bits(x: f32) -> u16 {
    let u = x.to_bits();
    if x.is_nan() {
        return ((u >> 16) | 0x40) as u16;
    }
    (u.wrapping_add(0x7fff + ((u >> 16) & 1)) >> 16) as u16
}

/// Rounds a `Float` (f64) to bf16 directly (§6.2), with the rounding of
/// [`f32_to_bf16_bits`].
pub fn f64_to_bf16_bits(x: f64) -> u16 {
    let b = x.to_bits();
    let sign = ((b >> 48) & 0x8000) as u16;
    let exp = ((b >> 52) & 0x7ff) as i32;
    let frac = b & 0xf_ffff_ffff_ffff;
    if exp == 0x7ff {
        if frac == 0 {
            return sign | 0x7f80;
        }
        return sign | 0x7fc0 | (frac >> 45) as u16;
    }
    if exp == 0 {
        // Zero, or an f64 subnormal (far below the smallest bf16 subnormal).
        return sign;
    }
    sign | narrow_magnitude(&BF16, exp - 1023, frac | (1u64 << 52), 52)
}

/// Widens bf16 bits to f32. Exact (a 16-bit shift).
pub fn bf16_bits_to_f32(h: u16) -> f32 {
    f32::from_bits(u32::from(h) << 16)
}

/// Widens bf16 bits to a `Float`. Exact.
pub fn bf16_bits_to_f64(h: u16) -> f64 {
    f64::from(bf16_bits_to_f32(h))
}

/// The `Int` to `I8` conversion of §6.2: the low 8 bits.
pub const fn wrap_i8(x: i64) -> i8 {
    x as i8
}

/// The `Int` to `U8` conversion of §6.2: the low 8 bits.
pub const fn wrap_u8(x: i64) -> u8 {
    x as u8
}

/// The `Int` to `I32` conversion of §6.2: the low 32 bits.
pub const fn wrap_i32(x: i64) -> i32 {
    x as i32
}
