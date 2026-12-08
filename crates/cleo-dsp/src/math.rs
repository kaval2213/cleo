//! `exp`, `tanh` and `softplus` of the same bits on every target, for the circuit voices' solvers: no call to
//! the system's libm, no branch.

// ln 2 in two parts (Cody and Waite 1980, "Software Manual for the Elementary Functions"): the
// high part's last 21 bits of mantissa are zero, so `k * LN2_HI` is exact for every `k` of the range.
const LN2_HI: f64 = f64::from_bits(0x3fe6_2e42_fee0_0000);
const LN2_LO: f64 = f64::from_bits(0x3dea_39ef_3579_3c76);
// 1.5 * 2^52: adding and taking it away rounds to the nearest integer.
const ROUNDER: f64 = 6755399441055744.0;
// e^r on |r| <= ln 2 / 2: the Chebyshev interpolant of degree 11, within 2e-17.
const EXP_COEFFICIENTS: [f64; 12] = [
    1.0,
    1.0,
    0.5000000000000019,
    0.1666666666666668,
    0.0416666666664881,
    0.008333333333319601,
    0.0013888888952314775,
    0.00019841269890047113,
    2.4801485482328494e-05,
    2.755724091857897e-06,
    2.763263963904103e-07,
    2.5110037605963777e-08,
];

/// e^x within 4e-15 of it relatively; `x` is clamped to -708 … 709, where e^x is normal.
pub fn exp(x: f64) -> f64 {
    let x = x.clamp(-708.0, 709.0);
    let k = (x * std::f64::consts::LOG2_E + ROUNDER) - ROUNDER;
    let r = (x - k * LN2_HI) - k * LN2_LO;
    let polynomial = EXP_COEFFICIENTS
        .iter()
        .rev()
        .fold(0.0, |sum, &c| sum * r + c);
    polynomial * f64::from_bits(((k as i64 + 1023) as u64) << 52)
}

/// tanh(x) within 4e-15 of it.
pub fn tanh(x: f64) -> f64 {
    let e = exp(2.0 * x);
    (e - 1.0) / (e + 1.0)
}

/// ln(1 + e^x) within 4e-15 of it: `max(x, 0) + ln(1 + u)` for `u = e^(−|x|)`, the logarithm
/// by the series of `2 artanh(u / (2 + u))`, whose ratio `(u / (2 + u))²` is at most 1/9.
pub fn softplus(x: f64) -> f64 {
    let u = exp(-x.abs());
    let s = u / (2.0 + u);
    let s2 = s * s;
    // 18 odd terms: the 19th is below 9^-18 of the first
    let series = (0..18)
        .rev()
        .fold(0.0, |sum, k| sum * s2 + 1.0 / f64::from(2 * k + 1));
    x.max(0.0) + 2.0 * s * series
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points(from: f64, to: f64, count: usize) -> impl Iterator<Item = f64> {
        (0..=count).map(move |i| from + (to - from) * i as f64 / count as f64)
    }

    #[test]
    fn exp_is_within_4e_15_of_the_reference() {
        for x in points(-708.0, 709.0, 200_000).chain(points(-1.0, 1.0, 100_000)) {
            let error = (exp(x) / x.exp() - 1.0).abs();
            assert!(error <= 4e-15, "exp({x}): {error:e}");
        }
    }

    #[test]
    fn tanh_is_within_4e_15_of_the_reference() {
        for x in points(-40.0, 40.0, 200_000).chain(points(-1e-3, 1e-3, 1000)) {
            let error = (tanh(x) - x.tanh()).abs();
            assert!(error <= 4e-15, "tanh({x}): {error:e}");
        }
    }

    #[test]
    fn softplus_is_within_4e_15_of_the_reference() {
        for x in points(-40.0, 40.0, 200_000).chain(points(-1e-3, 1e-3, 1000)) {
            let reference = x.max(0.0) + (-x.abs()).exp().ln_1p();
            let error = (softplus(x) / reference - 1.0).abs();
            assert!(error <= 4e-15, "softplus({x}): {error:e}");
        }
    }

    #[test]
    fn out_of_range_arguments_clamp() {
        assert_eq!(exp(1000.0), exp(709.0));
        assert!(exp(1000.0).is_finite());
        assert_eq!(exp(-1000.0), exp(-708.0));
        assert_eq!(tanh(1000.0), 1.0);
        assert_eq!(tanh(-1000.0), -1.0);
        assert!(exp(f64::NAN).is_nan());
    }

    #[test]
    fn every_target_computes_the_same_bits() {
        for &(x, exp_bits, tanh_bits) in BITS {
            let x = f64::from_bits(x);
            assert_eq!(exp(x).to_bits(), exp_bits, "exp({x})");
            assert_eq!(tanh(x).to_bits(), tanh_bits, "tanh({x})");
        }
    }

    // (x, exp(x), tanh(x)) as bits, computed on x86_64 Linux.
    const BITS: &[(u64, u64, u64)] = &[
        (0x0000000000000000, 0x3ff0000000000000, 0x0000000000000000), // 0e0
        (0x8000000000000000, 0x3ff0000000000000, 0x0000000000000000), // -0e0
        (0x01a56e1fc2f8f359, 0x3ff0000000000000, 0x0000000000000000), // 1e-300
        (0x3d719799812dea11, 0x3ff0000000001198, 0x3d71977fffffeca8), // 1e-12
        (0xbd719799812dea11, 0x3fefffffffffdcd1, 0xbd71978000001358), // -1e-12
        (0x3fb999999999999a, 0x3ff1aec7b35a00d4, 0x3fb983d7795f413b), // 1e-1
        (0xbfb999999999999a, 0x3fecf46d99d52b3a, 0xbfb983d7795f413c), // -1e-1
        (0x3fbf9add3739635f, 0x3ff21a380e17ced3, 0x3fbf7201e17dee57), // 1.23456789e-1
        (0x3fe0000000000000, 0x3ffa61298e1e069c, 0x3fdd9353d7568af4), // 5e-1
        (0xbfe0000000000000, 0x3fe368b2fc6f960a, 0xbfdd9353d7568af3), // -5e-1
        (0x3fd62e42fefa39ef, 0x3ff6a09e667f3bcc, 0x3fd5555555555555), // 3.4657359027997264e-1
        (0xbfd62e42fefa39ef, 0x3fe6a09e667f3bcc, 0xbfd5555555555555), // -3.4657359027997264e-1
        (0x3fd62e42fefa39f0, 0x3ff6a09e667f3bcd, 0x3fd5555555555555), // 3.465735902799727e-1
        (0x3ff0000000000000, 0x4005bf0a8b14576a, 0x3fe85efab514f394), // 1e0
        (0xbff0000000000000, 0x3fd78b56362cef38, 0xbfe85efab514f394), // -1e0
        (0x4004000000000000, 0x40285d6fd931e0bb, 0x3fef9258260a71c2), // 2.5e0
        (0xc00d99999999999a, 0x3f99511fc6871044, 0xbfeff5fdc948488c), // -3.7e0
        (0x4024000000000000, 0x40d5829dcf950560, 0x3feffffffdc96f35), // 1e1
        (0xc024000000000000, 0x3f07cd79b5647c9a, 0xbfeffffffdc96f35), // -1e1
        (0x403319999999999a, 0x41a783b290d4dbe0, 0x3ff0000000000000), // 1.91e1
        (0xc03319999999999a, 0x3e35c61b21f740fe, 0xbff0000000000000), // -1.91e1
        (0x4039b33333333333, 0x4240e156ac1fe660, 0x3ff0000000000000), // 2.57e1
        (0xc0434ccccccccccd, 0x3c73dcc949a34c72, 0xbff0000000000000), // -3.86e1
        (0x4059133333333333, 0x48fa08a5754ae034, 0x3ff0000000000000), // 1.003e2
        (0xc059133333333333, 0x36e3aab0c9589e7b, 0xbff0000000000000), // -1.003e2
        (0x4085e00000000000, 0x7f0d945df4f8ec8e, 0x3ff0000000000000), // 7e2
        (0xc0861f3333333333, 0x001a4904f4342894, 0xbff0000000000000), // -7.079e2
        (0x4086280000000000, 0x7fdd422d2be5dc9b, 0x3ff0000000000000), // 7.09e2
        (0xc086200000000000, 0x0017c8ab2288c9ac, 0xbff0000000000000), // -7.08e2
        (0x408f400000000000, 0x7fdd422d2be5dc9b, 0x3ff0000000000000), // 1e3
    ];
}
