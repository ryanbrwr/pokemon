//! Port of V8 src/base/ieee754.cc used by the neural policy. See V8-LICENSE.
//! Copyright 2016 the V8 project authors and 1993 Sun Microsystems, Inc.
//! Permission to use, copy, modify, and distribute this software is freely granted,
//! provided that this notice is preserved.
#![allow(clippy::excessive_precision)]
#[inline]
fn ma(a: f64, b: f64, c: f64) -> f64 {
    #[cfg(target_arch = "aarch64")]
    {
        a.mul_add(b, c)
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        a * b + c
    }
}
const HI: f64 = 6.93147180369123816490e-01;
const LO: f64 = 1.90821492927058770002e-10;
fn pow2(k: i32) -> f64 {
    f64::from_bits(((1023 + k) as u64) << 52)
}
fn reduction(x: f64, h: u32) -> (i32, f64, f64) {
    let sign = if x.is_sign_negative() { -1 } else { 1 };
    let k = if h < 0x3ff0a2b2 {
        sign
    } else {
        ma(std::f64::consts::LOG2_E, x, 0.5 * sign as f64) as i32
    };
    (k, ma(-(k as f64), HI, x), k as f64 * LO)
}
pub fn exp(mut x: f64) -> f64 {
    if x.is_nan() || x > 709.782712893384 {
        return if x.is_nan() { x } else { f64::INFINITY };
    }
    if x < -745.1332191019411 {
        return 0.;
    }
    if x == 1. {
        return std::f64::consts::E;
    }
    let h = (x.abs().to_bits() >> 32) as u32;
    let (k, hi, lo) = if h > 0x3fd62e42 {
        reduction(x, h)
    } else {
        (0, 0., 0.)
    };
    if k != 0 {
        x = hi - lo
    } else if h < 0x3e300000 {
        return 1. + x;
    }
    let t = x * x;
    let p = ma(
        t,
        ma(
            t,
            ma(
                t,
                ma(t, 4.13813679705723846039e-08, -1.65339022054652515390e-06),
                6.61375632143793436117e-05,
            ),
            -2.77777777770155933842e-03,
        ),
        1.66666666666666019037e-01,
    );
    let c = ma(-t, p, x);
    if k == 0 {
        return 1. - ((x * c) / (c - 2.) - x);
    }
    let y = 1. - ((lo - x * c / (2. - c)) - hi);
    if k == 1024 {
        y * 2. * pow2(1023)
    } else if k >= -1021 {
        y * pow2(k)
    } else {
        y * pow2(k + 1000) * pow2(-1000)
    }
}
pub fn expm1(mut x: f64) -> f64 {
    if x.is_nan() {
        return x;
    }
    if x > 709.782712893384 {
        return f64::INFINITY;
    }
    if x < -38.816242111356935 {
        return -1.;
    }
    let h = (x.abs().to_bits() >> 32) as u32;
    let mut k = 0;
    let mut correction = 0.;
    if h > 0x3fd62e42 {
        let (n, hi, lo) = reduction(x, h);
        k = n;
        x = hi - lo;
        correction = (hi - x) - lo;
    } else if h < 0x3c900000 {
        return x;
    }
    let hf = 0.5 * x;
    let hs = x * hf;
    let q = ma(
        hs,
        ma(
            hs,
            ma(
                hs,
                ma(
                    hs,
                    ma(hs, -2.01099218183624371326e-07, 4.00821782732936239552e-06),
                    -7.93650757867487942473e-05,
                ),
                1.58730158725481460165e-03,
            ),
            -3.33333333333331316428e-02,
        ),
        1.,
    );
    let t = ma(-q, hf, 3.);
    let e = hs * ((q - t) / ma(-x, t, 6.));
    if k == 0 {
        return x - ma(x, e, -hs);
    }
    let e = ma(x, e - correction, -correction) - hs;
    if k == -1 {
        return ma(0.5, x - e, -0.5);
    }
    if k == 1 {
        return if x < -0.25 {
            -2. * (e - (x + 0.5))
        } else {
            ma(2., x - e, 1.)
        };
    }
    if k <= -2 || k > 56 {
        let y = 1. - (e - x);
        return if k == 1024 {
            y * 2. * pow2(1023) - 1.
        } else {
            ma(y, pow2(k), -1.)
        };
    }
    if k < 20 {
        (1. - pow2(-k) - (e - x)) * pow2(k)
    } else {
        (1. + (x - (e + pow2(-k)))) * pow2(k)
    }
}
pub fn tanh(x: f64) -> f64 {
    let a = x.abs();
    if a < 2.0f64.powi(-28) || x.is_nan() {
        return x;
    }
    let z = if a >= 22. {
        1.
    } else if a >= 1. {
        1. - 2. / (expm1(2. * a) + 2.)
    } else {
        let t = expm1(-2. * a);
        -t / (t + 2.)
    };
    z.copysign(x)
}
const LG: [f64; 7] = [
    6.666666666666735130e-01,
    3.999999999940941908e-01,
    2.857142874366239149e-01,
    2.222219843214978396e-01,
    1.818357216161805012e-01,
    1.531383769920937332e-01,
    1.479819860511658591e-01,
];
fn high(x: f64) -> i32 {
    (x.to_bits() >> 32) as i32
}
fn set_high(x: f64, h: i32) -> f64 {
    f64::from_bits(((h as u32 as u64) << 32) | (x.to_bits() & 0xffff_ffff))
}
pub fn log(mut x: f64) -> f64 {
    if x <= 0. {
        return if x == 0. { f64::NEG_INFINITY } else { f64::NAN };
    }
    if !x.is_finite() {
        return x;
    }
    let mut k = 0;
    if high(x) < 0x00100000 {
        k -= 54;
        x *= pow2(54);
    }
    let mut h = high(x);
    k += (h >> 20) - 1023;
    h &= 0xfffff;
    let norm = (h + 0x95f64) & 0x100000;
    x = set_high(x, h | (norm ^ 0x3ff00000));
    k += norm >> 20;
    let f = x - 1.;
    let dk = k as f64;
    if ((2 + h) & 0xfffff) < 3 {
        if f == 0. {
            return ma(dk, HI, dk * LO);
        }
        let r = f * f * ma(-1. / 3., f, 0.5);
        return if k == 0 {
            f - r
        } else {
            ma(dk, HI, -(ma(-dk, LO, r) - f))
        };
    }
    let s = f / (2. + f);
    let z = s * s;
    let w = z * z;
    let t1 = w * ma(w, ma(w, LG[5], LG[3]), LG[1]);
    let t2 = z * ma(w, ma(w, ma(w, LG[6], LG[4]), LG[2]), LG[0]);
    let r = t2 + t1;
    if ((h - 0x6147a) | (0x6b851 - h)) > 0 {
        let half = 0.5 * f * f;
        if k == 0 {
            f - ma(-s, half + r, half)
        } else {
            ma(dk, HI, -((half - ma(s, half + r, dk * LO)) - f))
        }
    } else if k == 0 {
        ma(-s, f - r, f)
    } else {
        ma(dk, HI, -(ma(s, f - r, -(dk * LO)) - f))
    }
}
pub fn log1p(x: f64) -> f64 {
    if x <= -1. {
        return if x == -1. {
            f64::NEG_INFINITY
        } else {
            f64::NAN
        };
    }
    if !x.is_finite() {
        return x;
    }
    let h = high(x);
    let mut k = 1;
    let mut f = 0.;
    let mut hu = 0;
    let mut c = 0.;
    if h < 0x3fda827a {
        let ax = h & 0x7fffffff;
        if ax < 0x3e200000 {
            return if ax < 0x3c900000 {
                x
            } else {
                ma(-0.5, x * x, x)
            };
        }
        if h > 0 || h <= 0xbfd2bec4u32 as i32 {
            k = 0;
            f = x;
            hu = 1;
        }
    }
    if k != 0 {
        let mut u = if h < 0x43400000 { 1. + x } else { x };
        hu = high(u);
        k = (hu >> 20) - 1023;
        if h < 0x43400000 {
            c = if k > 0 { 1. - (u - x) } else { x - (u - 1.) };
            c /= u;
        }
        hu &= 0xfffff;
        if hu < 0x6a09e {
            u = set_high(u, hu | 0x3ff00000)
        } else {
            k += 1;
            u = set_high(u, hu | 0x3fe00000);
            hu = (0x100000 - hu) >> 2
        }
        f = u - 1.;
    }
    let half = 0.5 * f * f;
    let dk = k as f64;
    if hu == 0 {
        if f == 0. {
            return if k == 0 {
                0.
            } else {
                ma(dk, HI, ma(dk, LO, c))
            };
        }
        let r = half * ma(-2. / 3., f, 1.);
        return if k == 0 {
            f - r
        } else {
            ma(dk, HI, -((r - ma(dk, LO, c)) - f))
        };
    }
    let s = f / (2. + f);
    let z = s * s;
    let r = z * LG.iter().rev().skip(1).fold(LG[6], |p, a| ma(z, p, *a));
    if k == 0 {
        f - ma(-s, half + r, half)
    } else {
        ma(dk, HI, -((half - ma(s, half + r, ma(dk, LO, c))) - f))
    }
}
