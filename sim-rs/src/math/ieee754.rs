//! port of V8 src/base/ieee754.cc: sin, cos and atan2 (Node 24). See V8-LICENSE.
//! Copyright 2016 the V8 project authors. All rights reserved.
//! Based on fdlibm, Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
//! Permission to use, copy, modify, and distribute this software is freely granted,
//! provided that this notice is preserved.
#![allow(clippy::excessive_precision)]
// port of ieee754.cc floating-point evaluation on the worker target.
// V8 on arm64 contracts multiply-add instructions. Its baseline x86-64 code
// evaluates the product and sum separately. Keep that rounding boundary explicit.
#[inline]
fn madd(x: f64, y: f64, z: f64) -> f64 {
    #[cfg(target_arch = "aarch64")]
    {
        x.mul_add(y, z)
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        x * y + z
    }
}

// port of ieee754.cc:GET_HIGH_WORD
fn hi(x: f64) -> i32 {
    (x.to_bits() >> 32) as i32
}
// port of ieee754.cc:INSERT_WORDS
fn with_hi_lo(h: u32, l: u32) -> f64 {
    f64::from_bits(((h as u64) << 32) | l as u64)
}

// port of ieee754.cc:__kernel_sin
fn kernel_sin(x: f64, y: f64, iy: i32) -> f64 {
    const HALF: f64 = 5.0e-01;
    const S1: f64 = -1.66666666666666324348e-01;
    const S2: f64 = 8.33333333332248946124e-03;
    const S3: f64 = -1.98412698298579493134e-04;
    const S4: f64 = 2.75573137070700676789e-06;
    const S5: f64 = -2.50507602534068634195e-08;
    const S6: f64 = 1.58969099521155010221e-10;
    let ix = hi(x) & 0x7fffffff;
    if ix < 0x3e400000 && (x as i32) == 0 {
        return x;
    }
    let z = x * x;
    let v = z * x;
    let r = madd(z, madd(z, madd(z, madd(z, S6, S5), S4), S3), S2);
    if iy == 0 {
        madd(v, madd(z, r, S1), x)
    } else {
        x - madd(-v, S1, madd(z, madd(HALF, y, -(v * r)), -y))
    }
}

// port of ieee754.cc:__kernel_cos
fn kernel_cos(x: f64, y: f64) -> f64 {
    const C1: f64 = 4.16666666666666019037e-02;
    const C2: f64 = -1.38888888888741095749e-03;
    const C3: f64 = 2.48015872894767294178e-05;
    const C4: f64 = -2.75573143513906633035e-07;
    const C5: f64 = 2.08757232129817482790e-09;
    const C6: f64 = -1.13596475577881948265e-11;
    let ix = hi(x) & 0x7fffffff;
    if ix < 0x3e400000 && (x as i32) == 0 {
        return 1.0;
    }
    let z = x * x;
    let r = z * madd(
        z,
        madd(z, madd(z, madd(z, madd(z, C6, C5), C4), C3), C2),
        C1,
    );
    if ix < 0x3fd33333 {
        return 1.0 - madd(0.5, z, -madd(z, r, -(x * y)));
    }
    let qx = if ix > 0x3fe90000 {
        0.28125
    } else {
        with_hi_lo((ix - 0x00200000) as u32, 0)
    };
    let hz = 0.5 * z - qx;
    let a = 1.0 - qx;
    a - (hz - madd(z, r, -(x * y)))
}

// port of ieee754.cc:__ieee754_rem_pio2
fn rem_pio2(x: f64) -> (i32, f64, f64) {
    const INVPIO2: f64 = 6.36619772367581382433e-01;
    const PIO2_1: f64 = 1.57079632673412561417e+00;
    const PIO2_1T: f64 = 6.07710050650619224932e-11;
    const PIO2_2: f64 = 6.07710050630396597660e-11;
    const PIO2_2T: f64 = 2.02226624879595063154e-21;
    const PIO2_3: f64 = 2.02226624871116645580e-21;
    const PIO2_3T: f64 = 8.47842766036889956997e-32;
    const NPIO2_HW: [i32; 32] = [
        0x3FF921FB, 0x400921FB, 0x4012D97C, 0x401921FB, 0x401F6A7A, 0x4022D97C, 0x4025FDBB,
        0x402921FB, 0x402C463A, 0x402F6A7A, 0x4031475C, 0x4032D97C, 0x40346B9C, 0x4035FDBB,
        0x40378FDB, 0x403921FB, 0x403AB41B, 0x403C463A, 0x403DD85A, 0x403F6A7A, 0x40407E4C,
        0x4041475C, 0x4042106C, 0x4042D97C, 0x4043A28C, 0x40446B9C, 0x404534AC, 0x4045FDBB,
        0x4046C6CB, 0x40478FDB, 0x404858EB, 0x404921FB,
    ];
    let hx = hi(x);
    let ix = hx & 0x7fffffff;
    if ix <= 0x3fe921fb {
        return (0, x, 0.0);
    }
    if ix < 0x4002d97c {
        return if hx > 0 {
            let mut z = x - PIO2_1;
            if ix != 0x3ff921fb {
                let y0 = z - PIO2_1T;
                (1, y0, (z - y0) - PIO2_1T)
            } else {
                z -= PIO2_2;
                let y0 = z - PIO2_2T;
                (1, y0, (z - y0) - PIO2_2T)
            }
        } else {
            let mut z = x + PIO2_1;
            if ix != 0x3ff921fb {
                let y0 = z + PIO2_1T;
                (-1, y0, (z - y0) + PIO2_1T)
            } else {
                z += PIO2_2;
                let y0 = z + PIO2_2T;
                (-1, y0, (z - y0) + PIO2_2T)
            }
        };
    }
    if ix > 0x413921fb {
        return large_reduction(x);
    }
    let t = x.abs();
    let n = madd(t, INVPIO2, 0.5) as i32;
    let fnn = n as f64;
    let mut r = madd(-fnn, PIO2_1, t);
    let mut w = fnn * PIO2_1T;
    let mut y0;
    if n < 32 && ix != NPIO2_HW[(n - 1) as usize] {
        y0 = r - w;
    } else {
        let j = ix >> 20;
        y0 = r - w;
        let mut i = j - ((hi(y0) >> 20) & 0x7ff);
        if i > 16 {
            let t = r;
            w = fnn * PIO2_2;
            r = t - w;
            w = madd(fnn, PIO2_2T, -((t - r) - w));
            y0 = r - w;
            i = j - ((hi(y0) >> 20) & 0x7ff);
            if i > 49 {
                let t = r;
                w = fnn * PIO2_3;
                r = t - w;
                w = madd(fnn, PIO2_3T, -((t - r) - w));
                y0 = r - w;
            }
        }
    }
    let y1 = (r - y0) - w;
    if hx < 0 { (-n, -y0, -y1) } else { (n, y0, y1) }
}

// port of ieee754.cc:sin
pub fn sin(x: f64) -> f64 {
    let ix = hi(x) & 0x7fffffff;
    if ix <= 0x3fe921fb {
        return kernel_sin(x, 0.0, 0);
    }
    if ix >= 0x7ff00000 {
        return x - x;
    }
    let (n, a, b) = rem_pio2(x);
    match n & 3 {
        0 => kernel_sin(a, b, 1),
        1 => kernel_cos(a, b),
        2 => -kernel_sin(a, b, 1),
        _ => -kernel_cos(a, b),
    }
}

// port of ieee754.cc:cos
pub fn cos(x: f64) -> f64 {
    let ix = hi(x) & 0x7fffffff;
    if ix <= 0x3fe921fb {
        return kernel_cos(x, 0.0);
    }
    if ix >= 0x7ff00000 {
        return x - x;
    }
    let (n, a, b) = rem_pio2(x);
    match n & 3 {
        0 => kernel_cos(a, b),
        1 => -kernel_sin(a, b, 1),
        2 => -kernel_cos(a, b),
        _ => kernel_sin(a, b, 1),
    }
}

const TWO_OVER_PI: [u32; 66] = [
    0xA2F983, 0x6E4E44, 0x1529FC, 0x2757D1, 0xF534DD, 0xC0DB62, 0x95993C, 0x439041, 0xFE5163,
    0xABDEBB, 0xC561B7, 0x246E3A, 0x424DD2, 0xE00649, 0x2EEA09, 0xD1921C, 0xFE1DEB, 0x1CB129,
    0xA73EE8, 0x8235F5, 0x2EBB44, 0x84E99C, 0x7026B4, 0x5F7E41, 0x3991D6, 0x398353, 0x39F49C,
    0x845F8B, 0xBDF928, 0x3B1FF8, 0x97FFDE, 0x05980F, 0xEF2F11, 0x8B5A0A, 0x6D1F6D, 0x367ECF,
    0x27CB09, 0xB74F46, 0x3F669E, 0x5FEA2D, 0x7527BA, 0xC7EBE5, 0xF17B3D, 0x0739F7, 0x8A5292,
    0xEA6BFB, 0x5FB11F, 0x8D5D08, 0x560330, 0x46FC7B, 0x6BABF0, 0xCFBC20, 0x9AF436, 0x1DA9E3,
    0x91615E, 0xE61B08, 0x659985, 0x5F14A0, 0x68408D, 0xFFD880, 0x4D7327, 0x310606, 0x1556CA,
    0x73A8C9, 0x60E27B, 0xC08C6B,
];
const PIO2: [f64; 8] = [
    1.57079625129699707031e+00,
    7.54978941586159635335e-08,
    5.39030252995776476554e-15,
    3.28200341580791294123e-22,
    1.27065575308067607349e-29,
    1.22933308981111328932e-36,
    2.73370053816464559624e-44,
    2.16741683877804819444e-51,
];
const ATAN_HI: [f64; 4] = [
    4.63647609000806093515e-01,
    7.85398163397448278999e-01,
    9.82793723247329054082e-01,
    1.57079632679489655800e+00,
];
const ATAN_LO: [f64; 4] = [
    2.26987774529616870924e-17,
    3.06161699786838301793e-17,
    1.39033110312309984516e-17,
    6.12323399573676603587e-17,
];
const AT: [f64; 11] = [
    3.33333333333329318027e-01,
    -1.99999999998764832476e-01,
    1.42857142725034663711e-01,
    -1.11111104054623557880e-01,
    9.09088713343650656196e-02,
    -7.69187620504482999495e-02,
    6.66107313738753120669e-02,
    -5.83357013379057348645e-02,
    4.97687799461593236017e-02,
    -3.65315727442169155270e-02,
    1.62858201153657823623e-02,
];

// port of ieee754.cc:__ieee754_rem_pio2 (positive argument in base 2^24).
fn large_reduction(x: f64) -> (i32, f64, f64) {
    let bits = x.abs().to_bits();
    let e0 = (bits >> 52) as i32 - 1046;
    let mut z = f64::from_bits((1046u64 << 52) | (bits & 0x000f_ffff_ffff_ffff));
    let mut chunks = [0.0; 3];
    for chunk in &mut chunks[..2] {
        *chunk = z.trunc();
        z = (z - *chunk) * 16777216.0;
    }
    chunks[2] = z;
    let nx = if chunks[2] != 0.0 {
        3
    } else if chunks[1] != 0.0 {
        2
    } else {
        1
    };
    let (n, a, b) = kernel_rem_pio2(&chunks[..nx], e0);
    if x.is_sign_negative() {
        (-n, -a, -b)
    } else {
        (n, a, b)
    }
}

// Exact power-of-two scale; all exponents in this kernel are normal.
// port of ieee754.cc:scalbn (normal power-of-two scale in __kernel_rem_pio2)
fn scale(value: f64, exponent: i32) -> f64 {
    value * f64::from_bits(((exponent + 1023) as u64) << 52)
}

// port of ieee754.cc:__kernel_rem_pio2, precision 2 (the only caller).
fn kernel_rem_pio2(input: &[f64], e0: i32) -> (i32, f64, f64) {
    const BASE: f64 = 16777216.0;
    const INV_BASE: f64 = 1.0 / BASE;
    const JK: usize = 4;
    let jv = ((e0 - 3) / 24).max(0) as usize;
    let mut q0 = e0 - 24 * (jv as i32 + 1);
    let mut q = [0.0; 20];
    let mut iq = [0i32; 20];
    let mut fractions = [0.0; 20];
    // Convolution of the input chunks and selected 24-bit digits of 2/pi.
    let product = |i: usize| {
        let mut sum = 0.0;
        for (j, &chunk) in input.iter().enumerate() {
            let digit = (jv + i).checked_sub(j).map_or(0, |k| TWO_OVER_PI[k]);
            sum = madd(chunk, digit as f64, sum);
        }
        sum
    };
    for (i, term) in q[..=JK].iter_mut().enumerate() {
        *term = product(i);
    }
    let mut jz = JK;
    let (n, ih, mut z) = loop {
        let mut z = q[jz];
        for j in (1..=jz).rev() {
            let carry = (INV_BASE * z) as i32 as f64;
            iq[jz - j] = (z - BASE * carry) as i32;
            z = q[j - 1] + carry;
        }
        z = scale(z, q0);
        z -= 8.0 * (z * 0.125).floor();
        let mut n = z as i32;
        z -= n as f64;
        let ih = if q0 > 0 {
            let extra = iq[jz - 1] >> (24 - q0);
            n += extra;
            iq[jz - 1] -= extra << (24 - q0);
            iq[jz - 1] >> (23 - q0)
        } else if q0 == 0 {
            iq[jz - 1] >> 23
        } else if z >= 0.5 {
            2
        } else {
            0
        };
        if ih > 0 {
            n += 1;
            let mut carry = false;
            for digit in &mut iq[..jz] {
                if carry {
                    *digit = 0xffffff - *digit;
                } else if *digit != 0 {
                    carry = true;
                    *digit = 0x1000000 - *digit;
                }
            }
            if q0 == 1 {
                iq[jz - 1] &= 0x7fffff;
            } else if q0 == 2 {
                iq[jz - 1] &= 0x3fffff;
            }
            if ih == 2 {
                z = 1.0 - z;
                if carry {
                    z -= scale(1.0, q0);
                }
            }
        }
        if z == 0.0 && iq[JK..jz].iter().all(|&digit| digit == 0) {
            let mut extra = 1;
            while extra <= JK && iq[JK - extra] == 0 {
                extra += 1;
            }
            for (i, term) in q.iter_mut().enumerate().skip(jz + 1).take(extra) {
                *term = product(i);
            }
            jz += extra;
            continue;
        }
        break (n, ih, z);
    };
    if z == 0.0 {
        jz -= 1;
        q0 -= 24;
        while iq[jz] == 0 {
            jz -= 1;
            q0 -= 24;
        }
    } else {
        z = scale(z, -q0);
        if z >= BASE {
            let carry = (INV_BASE * z) as i32;
            iq[jz] = (z - BASE * carry as f64) as i32;
            jz += 1;
            q0 += 24;
            iq[jz] = carry;
        } else {
            iq[jz] = z as i32;
        }
    }
    let mut factor = scale(1.0, q0);
    for i in (0..=jz).rev() {
        q[i] = factor * iq[i] as f64;
        factor *= INV_BASE;
    }
    for i in (0..=jz).rev() {
        let mut sum = 0.0;
        for k in 0..=JK.min(jz - i) {
            sum = madd(PIO2[k], q[i + k], sum);
        }
        fractions[jz - i] = sum;
    }
    let first = fractions[..=jz].iter().rev().fold(0.0, |a, b| a + b);
    let tail = fractions[1..=jz]
        .iter()
        .fold(fractions[0] - first, |a, b| a + b);
    if ih == 0 {
        (n & 7, first, tail)
    } else {
        (n & 7, -first, -tail)
    }
}

// port of ieee754.cc:atan
fn atan(mut x: f64) -> f64 {
    let ix = hi(x) & 0x7fffffff;
    let negative = x.is_sign_negative();
    if ix >= 0x44100000 {
        return if x.is_nan() {
            x + x
        } else {
            std::f64::consts::FRAC_PI_2.copysign(x)
        };
    }
    let id = if ix < 0x3fdc0000 {
        if ix < 0x3e400000 {
            return x;
        }
        None
    } else {
        x = x.abs();
        if ix < 0x3fe60000 {
            x = (2.0 * x - 1.0) / (2.0 + x);
            Some(0)
        } else if ix < 0x3ff30000 {
            x = (x - 1.0) / (x + 1.0);
            Some(1)
        } else if ix < 0x40038000 {
            x = (x - 1.5) / madd(1.5, x, 1.0);
            Some(2)
        } else {
            x = -1.0 / x;
            Some(3)
        }
    };
    let z = x * x;
    let w = z * z;
    let s1 = z * madd(
        w,
        madd(
            w,
            madd(w, madd(w, madd(w, AT[10], AT[8]), AT[6]), AT[4]),
            AT[2],
        ),
        AT[0],
    );
    let s2 = w * madd(
        w,
        madd(w, madd(w, madd(w, AT[9], AT[7]), AT[5]), AT[3]),
        AT[1],
    );
    if let Some(i) = id {
        let result = ATAN_HI[i] - (madd(x, s1 + s2, -ATAN_LO[i]) - x);
        if negative { -result } else { result }
    } else {
        madd(-x, s1 + s2, x)
    }
}

// port of ieee754.cc:atan2
pub fn atan2(y: f64, x: f64) -> f64 {
    use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};
    const PI_LO: f64 = 1.2246467991473531772e-16;
    if x.is_nan() || y.is_nan() {
        return x + y;
    }
    if x == 1.0 {
        return atan(y);
    }
    if y == 0.0 {
        return if x.is_sign_negative() {
            PI.copysign(y)
        } else {
            y
        };
    }
    if x == 0.0 {
        return FRAC_PI_2.copysign(y);
    }
    if x.is_infinite() {
        let angle = if y.is_infinite() {
            if x.is_sign_negative() {
                3.0 * FRAC_PI_4
            } else {
                FRAC_PI_4
            }
        } else if x.is_sign_negative() {
            PI
        } else {
            0.0
        };
        return angle.copysign(y);
    }
    if y.is_infinite() {
        return FRAC_PI_2.copysign(y);
    }
    let k = ((hi(y) & 0x7fffffff) - (hi(x) & 0x7fffffff)) >> 20;
    if k > 60 {
        return FRAC_PI_2.copysign(y);
    }
    let z = if x < 0.0 && k < -60 {
        0.0
    } else {
        atan((y / x).abs())
    };
    if x.is_sign_negative() {
        (PI - (z - PI_LO)).copysign(y)
    } else {
        z.copysign(y)
    }
}
