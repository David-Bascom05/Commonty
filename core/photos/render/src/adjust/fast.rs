//! Logarithms, powers and roots fast enough for every pixel of a drag, each
//! within a few millionths of the exact one (tests below).

/// log2 of `x` above 0.
#[inline(always)]
pub fn log2(x: f32) -> f32 {
    // x = m · 2^e, m from √½ to √2
    let i = x.to_bits() as i32 - 0x3f35_04f3;
    let e = i >> 23;
    let m = f32::from_bits(((i & 0x007f_ffff) + 0x3f35_04f3) as u32);
    let t = (m - 1.0) / (m + 1.0);
    let s = t * t;
    e as f32 + t * (2.885_39 + s * (0.961_796_7 + s * (0.577_078 + s * 0.412_198_6)))
}

/// 2 to the `x`, from -120 to 120.
#[inline(always)]
pub fn exp2(x: f32) -> f32 {
    let x = x.clamp(-120.0, 120.0);
    let n = (x + 12_582_912.0) - 12_582_912.0;
    let f = x - n;
    let p = 1.0 + f * (std::f32::consts::LN_2 + f * (0.240_226_5 + f * (0.055_504_11 + f * (0.009_618_13 + f * 0.001_333_36))));
    f32::from_bits((p.to_bits() as i32 + ((n as i32) << 23)) as u32)
}

/// The third root, of a number below 0 too.
#[inline(always)]
pub fn cbrt(x: f32) -> f32 {
    let a = x.abs() + 1e-30;
    let mut y = f32::from_bits(a.to_bits() / 3 + 709_921_077);
    for _ in 0..2 { let c = y * y * y; y *= (c + 2.0 * a) / (2.0 * c + a); }
    y.copysign(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_good_as_exact() {
        for i in 0..400_000 {
            let x = 2f64.powf(f64::from(i) / 10_000.0 - 20.0) as f32;
            assert!((f64::from(log2(x)) - f64::from(x).log2()).abs() < 3e-6, "log2 {x}");
            assert!((f64::from(cbrt(-x)) + f64::from(x).cbrt()).abs() < 1e-6 * f64::from(x).cbrt() + 1e-9, "cbrt {x}");
            let p = f64::from(i) / 10_000.0 - 20.0;
            assert!((f64::from(exp2(p as f32)) / f64::from(p as f32).exp2() - 1.0).abs() < 4e-6, "exp2 {p}");
        }
        assert_eq!(cbrt(0.0), 0.0 + cbrt(0.0));
        assert!(cbrt(0.0).abs() < 1e-9);
    }
}
