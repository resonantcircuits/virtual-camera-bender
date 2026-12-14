//! The transcendental functions of `vcb_core::math`: the same bits on every platform.
//!
//! The pinned bit patterns were computed through the module with `libm` 0.2.16 and hold
//! on Linux, macOS and Windows alike. A change of one means a `libm` upgrade or an edit
//! of the module changed a result, and so possibly every golden frame: review it
//! together with the goldens.

use vcb_core::math;

/// Asserts that each `(name, value, bits)` has exactly the pinned bit pattern.
fn assert_bits_f64(cases: &[(&str, f64, u64)]) {
    for &(name, value, bits) in cases {
        assert_eq!(
            value.to_bits(),
            bits,
            "{name} is {value:e} ({:#018x}), pinned {bits:#018x} ({:e})",
            value.to_bits(),
            f64::from_bits(bits)
        );
    }
}

/// Asserts that each `(name, value, bits)` has exactly the pinned bit pattern.
fn assert_bits_f32(cases: &[(&str, f32, u32)]) {
    for &(name, value, bits) in cases {
        assert_eq!(
            value.to_bits(),
            bits,
            "{name} is {value:e} ({:#010x}), pinned {bits:#010x} ({:e})",
            value.to_bits(),
            f32::from_bits(bits)
        );
    }
}

#[test]
fn double_precision_results_have_fixed_bits() {
    assert_bits_f64(&[
        ("exp(-0.37)", math::exp(-0.37), 0x3fe6_1a7e_e209_faff),
        ("exp2(-1.5)", math::exp2(-1.5), 0x3fd6_a09e_667f_3bcd),
        ("ln(0.1)", math::ln(0.1), 0xc002_6bb1_bbb5_5515),
        ("ln_1p(-1e-3)", math::ln_1p(-1e-3), 0xbf50_6467_0d97_9b6f),
        ("log2(3)", math::log2(3.0), 0x3ff9_5c01_a39f_bd68),
        ("log10(0.05)", math::log10(0.05), 0xbff4_d104_d427_de80),
        (
            "powf(10, 0.3)",
            math::powf(10.0, 0.3),
            0x3fff_ec98_2d5b_b8af,
        ),
        (
            "powf(0.99999, 1704)",
            math::powf(0.999_99, 1704.0),
            0x3fef_7597_1933_56d0,
        ),
        ("sin(1)", math::sin(1.0), 0x3fea_ed54_8f09_0cee),
        ("cos(1)", math::cos(1.0), 0x3fe1_4a28_0fb5_068c),
        ("asin(0.3)", math::asin(0.3), 0x3fd3_8015_9e14_f6ff),
        ("atan(0.7)", math::atan(0.7), 0x3fe3_8b11_2d7b_d4ad),
        (
            "atan2(-0.4, 0.9)",
            math::atan2(-0.4, 0.9),
            0xbfda_c42f_fa7b_cbcf,
        ),
        (
            "hypot(3e-3, 4e-3)",
            math::hypot(3e-3, 4e-3),
            0x3f74_7ae1_47ae_147b,
        ),
    ]);
}

#[test]
fn single_precision_results_have_fixed_bits() {
    assert_bits_f32(&[
        ("exp(-0.37)", math::exp(-0.37), 0x3f30_d3f7),
        ("exp2(1.3)", math::exp2(1.3), 0x401d_9624),
        ("ln(2^-24)", math::ln(1.0 / 16_777_216.0), 0xc185_1592),
        ("ln(0.3)", math::ln(0.3), 0xbf9a_1bc8),
        ("ln_1p(0.25)", math::ln_1p(0.25), 0x3e64_7fbe),
        ("log2(0.3)", math::log2(0.3), 0xbfde_54e3),
        ("log10(7)", math::log10(7.0), 0x3f58_5858),
        ("powf(0.5, 1/2.4)", math::powf(0.5, 1.0 / 2.4), 0x3f3f_c887),
        ("powf(0.7, 2.4)", math::powf(0.7, 2.4), 0x3ed9_85e5),
        ("sin(2.5)", math::sin(2.5), 0x3f19_3578),
        ("cos(2.5)", math::cos(2.5), 0xbf4d_17bf),
        ("asin(-0.6)", math::asin(-0.6), 0xbf24_bc7e),
        ("atan(3)", math::atan(3.0), 0x3f9f_e0bb),
        ("atan2(1, -2)", math::atan2(1.0, -2.0), 0x402b_6374),
        ("hypot(1.5, 2.5)", math::hypot(1.5, 2.5), 0x403a_9728),
        ("cos_turns(0.1)", math::cos_turns(0.1), 0x3f4f_1bbd),
        ("cos_turns(0.3)", math::cos_turns(0.3), 0xbe9e_377c),
        (
            "cos_turns(12345 / 2^24)",
            math::cos_turns(12_345.0 / 16_777_216.0),
            0x3f7f_ff4d,
        ),
    ]);
}

#[test]
fn powi_multiplies_in_the_documented_order() {
    for x in [0.3_f64, 1.7, -2.9, 1e-3] {
        assert_eq!(math::powi(x, 0).to_bits(), 1.0_f64.to_bits());
        assert_eq!(math::powi(x, 1).to_bits(), x.to_bits());
        assert_eq!(math::powi(x, 2).to_bits(), (x * x).to_bits());
        // 5 is 101 in binary: x, then x^4 from two squarings.
        let x4 = (x * x) * (x * x);
        assert_eq!(math::powi(x, 5).to_bits(), (x * x4).to_bits());
        // -3: x times x^2, then the reciprocal.
        assert_eq!(math::powi(x, -3).to_bits(), (1.0 / (x * (x * x))).to_bits());
    }
    let y = 0.9_f32;
    assert_eq!(math::powi(y, 2).to_bits(), (y * y).to_bits());
}

#[test]
fn sin_cos_returns_the_bits_of_sin_and_cos() {
    for i in 0..2000 {
        let x = -50.0 + f64::from(i) * 0.05;
        let (sin, cos) = math::sin_cos(x);
        assert_eq!(
            (sin.to_bits(), cos.to_bits()),
            (math::sin(x).to_bits(), math::cos(x).to_bits())
        );
        let x = x as f32;
        let (sin, cos) = math::sin_cos(x);
        assert_eq!(
            (sin.to_bits(), cos.to_bits()),
            (math::sin(x).to_bits(), math::cos(x).to_bits())
        );
    }
}

#[test]
fn cos_turns_is_within_one_unit_of_the_exact_cosine() {
    // Every 31st of the 24-bit turns the noise draws, against the double-precision cosine
    // of 2 pi turns rounded to single precision.
    for k in (0..1_u32 << 24).step_by(31) {
        let turns = k as f32 / 16_777_216.0;
        let got = math::cos_turns(turns);
        let nearest = math::cos(std::f64::consts::TAU * f64::from(turns)) as f32;
        if nearest.abs() < 1e-12 {
            // A quarter turn, where cos_turns is exactly zero; tested below.
            continue;
        }
        let ulps = (i64::from(got.to_bits()) - i64::from(nearest.to_bits())).abs();
        assert!(
            got.signum() == nearest.signum() && ulps <= 1,
            "cos_turns({turns:e}) = {got:e}, the exact cosine rounds to {nearest:e}"
        );
    }
}

#[test]
fn cos_turns_is_exact_at_quarter_turns_and_even() {
    for (turns, cos) in [
        (0.0, 1.0),
        (0.25, 0.0),
        (0.5, -1.0),
        (0.75, 0.0),
        (1.0, 1.0),
        (3.5, -1.0),
    ] {
        assert_eq!(math::cos_turns(turns), cos, "cos_turns({turns})");
    }
    for k in (0..1_u32 << 24).step_by(4097) {
        let turns = k as f32 / 16_777_216.0;
        assert_eq!(
            math::cos_turns(-turns).to_bits(),
            math::cos_turns(turns).to_bits(),
            "cos_turns(-{turns:e})"
        );
    }
    // A whole number of turns beyond the single-precision mantissa, and no number.
    assert_eq!(math::cos_turns(1e30), 1.0);
    assert!(math::cos_turns(f32::INFINITY).is_nan());
    assert!(math::cos_turns(f32::NAN).is_nan());
}
