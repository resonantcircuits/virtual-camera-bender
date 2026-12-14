//! Transcendental functions that return the same bits on every platform.
//!
//! The `f32` and `f64` methods `exp`, `ln`, `powf`, `sin` and their kin call the
//! platform's maths library (glibc on Linux, Apple's libm, the Microsoft C runtime),
//! and Rust leaves their precision unspecified: the last bit of a result differs
//! between platforms, and the compiler may fold a call with constant arguments at build
//! time through the build machine's library. One such bit in a noise draw or a decay
//! can move an output level. The functions here compute in the pure-Rust `libm` crate
//! (a port of musl's maths library), and [`cos_turns`] in short polynomials of its
//! own, with ordinary IEEE arithmetic, so each result depends on its arguments alone,
//! on every target and in every build profile.
//!
//! The rule: transcendental maths whose result can reach a preset or a rendered byte
//! comes from this module, in this crate and in the crates built on it. The exactly
//! rounded IEEE operations (`+ - * /`, `sqrt`, `mul_add`, `abs`, `floor`, `round`,
//! `rem_euclid`) give the same bits everywhere and stay on `f32` and `f64`. The
//! workspace's `clippy.toml` disallows the float methods of unspecified precision, so a
//! new call fails the lint gate; a function not yet here is added here, backed by
//! `libm`. Code whose results only reach the screen, such as an icon's drawing, may opt
//! out with `#[expect(clippy::disallowed_methods, reason = "...")]`.
//!
//! Every function takes `f32` or `f64` through the [`Float`] trait and returns the
//! same type, so a call reads like the method it replaces; [`cos_turns`] takes an
//! `f32` angle in turns, for the noise's Gaussian draws.
//!
//! # Examples
//!
//! ```
//! use vcb_core::math;
//!
//! let gain = math::powf(10.0_f64, 6.0 / 20.0);
//! assert!((gain - 1.995_262_314_968_879_5).abs() < 1e-15);
//! assert_eq!(math::powi(3.0_f32, 4), 81.0);
//! ```

/// A float type the functions of this module accept: `f32` or `f64`.
///
/// The trait is sealed; its methods are private to this module.
pub trait Float: Copy + private::Libm {}

impl Float for f32 {}

impl Float for f64 {}

mod private {
    /// The `libm` routines behind the public functions, per float type.
    pub trait Libm: Sized {
        fn exp(self) -> Self;
        fn exp2(self) -> Self;
        fn ln(self) -> Self;
        fn ln_1p(self) -> Self;
        fn log2(self) -> Self;
        fn log10(self) -> Self;
        fn powf(self, n: Self) -> Self;
        fn powi(self, n: i32) -> Self;
        fn sin(self) -> Self;
        fn cos(self) -> Self;
        fn sin_cos(self) -> (Self, Self);
        fn asin(self) -> Self;
        fn atan(self) -> Self;
        fn atan2(self, x: Self) -> Self;
        fn hypot(self, y: Self) -> Self;
    }

    macro_rules! libm_impl {
        ($t:ty, $exp:ident, $exp2:ident, $ln:ident, $ln_1p:ident, $log2:ident,
         $log10:ident, $pow:ident, $sin:ident, $cos:ident, $sin_cos:ident, $asin:ident,
         $atan:ident, $atan2:ident, $hypot:ident) => {
            impl Libm for $t {
                #[inline]
                fn exp(self) -> Self {
                    libm::$exp(self)
                }
                #[inline]
                fn exp2(self) -> Self {
                    libm::$exp2(self)
                }
                #[inline]
                fn ln(self) -> Self {
                    libm::$ln(self)
                }
                #[inline]
                fn ln_1p(self) -> Self {
                    libm::$ln_1p(self)
                }
                #[inline]
                fn log2(self) -> Self {
                    libm::$log2(self)
                }
                #[inline]
                fn log10(self) -> Self {
                    libm::$log10(self)
                }
                #[inline]
                fn powf(self, n: Self) -> Self {
                    libm::$pow(self, n)
                }
                #[inline]
                fn powi(self, n: i32) -> Self {
                    // Binary exponentiation, the order of compiler-rt's `__powidf2`:
                    // the result takes the squares of the base its exponent's set bits
                    // select, lowest first.
                    let mut base = self;
                    let mut bits = n.unsigned_abs();
                    let mut result = 1.0;
                    loop {
                        if bits & 1 == 1 {
                            result *= base;
                        }
                        bits >>= 1;
                        if bits == 0 {
                            break;
                        }
                        base *= base;
                    }
                    if n < 0 { 1.0 / result } else { result }
                }
                #[inline]
                fn sin(self) -> Self {
                    libm::$sin(self)
                }
                #[inline]
                fn cos(self) -> Self {
                    libm::$cos(self)
                }
                #[inline]
                fn sin_cos(self) -> (Self, Self) {
                    libm::$sin_cos(self)
                }
                #[inline]
                fn asin(self) -> Self {
                    libm::$asin(self)
                }
                #[inline]
                fn atan(self) -> Self {
                    libm::$atan(self)
                }
                #[inline]
                fn atan2(self, x: Self) -> Self {
                    libm::$atan2(self, x)
                }
                #[inline]
                fn hypot(self, y: Self) -> Self {
                    libm::$hypot(self, y)
                }
            }
        };
    }

    libm_impl!(
        f32, expf, exp2f, logf, log1pf, log2f, log10f, powf, sinf, cosf, sincosf, asinf, atanf,
        atan2f, hypotf
    );
    libm_impl!(
        f64, exp, exp2, log, log1p, log2, log10, pow, sin, cos, sincos, asin, atan, atan2, hypot
    );
}

/// Returns `e^x`.
#[inline]
#[must_use]
pub fn exp<T: Float>(x: T) -> T {
    x.exp()
}

/// Returns `2^x`.
#[inline]
#[must_use]
pub fn exp2<T: Float>(x: T) -> T {
    x.exp2()
}

/// Returns the natural logarithm of `x`.
#[inline]
#[must_use]
pub fn ln<T: Float>(x: T) -> T {
    x.ln()
}

/// Returns `ln(1 + x)`, accurate for `x` near zero.
#[inline]
#[must_use]
pub fn ln_1p<T: Float>(x: T) -> T {
    x.ln_1p()
}

/// Returns the base-2 logarithm of `x`.
#[inline]
#[must_use]
pub fn log2<T: Float>(x: T) -> T {
    x.log2()
}

/// Returns the base-10 logarithm of `x`.
#[inline]
#[must_use]
pub fn log10<T: Float>(x: T) -> T {
    x.log10()
}

/// Returns `x` raised to the float power `n`.
#[inline]
#[must_use]
pub fn powf<T: Float>(x: T, n: T) -> T {
    x.powf(n)
}

/// Returns `x` raised to the integer power `n`, by repeated squaring.
///
/// The multiplications run in a fixed order: the result multiplies, lowest bit first,
/// the squares `x`, `x^2`, `x^4`, ... that the set bits of `|n|` select, starting from
/// one, and a negative `n` takes the reciprocal at the end. `powi(x, 2)` is `x * x`
/// exactly.
#[inline]
#[must_use]
pub fn powi<T: Float>(x: T, n: i32) -> T {
    x.powi(n)
}

/// Returns the sine of `x` radians.
#[inline]
#[must_use]
pub fn sin<T: Float>(x: T) -> T {
    x.sin()
}

/// Returns the cosine of `x` radians.
#[inline]
#[must_use]
pub fn cos<T: Float>(x: T) -> T {
    x.cos()
}

/// Returns the sine and the cosine of `x` radians.
#[inline]
#[must_use]
pub fn sin_cos<T: Float>(x: T) -> (T, T) {
    x.sin_cos()
}

/// Returns the arcsine of `x` in radians, in `[-pi/2, pi/2]`.
#[inline]
#[must_use]
pub fn asin<T: Float>(x: T) -> T {
    x.asin()
}

/// Returns the arctangent of `x` in radians, in `[-pi/2, pi/2]`.
#[inline]
#[must_use]
pub fn atan<T: Float>(x: T) -> T {
    x.atan()
}

/// Returns the angle of the point `(x, y)` in radians, in `[-pi, pi]`.
#[inline]
#[must_use]
pub fn atan2<T: Float>(y: T, x: T) -> T {
    y.atan2(x)
}

/// Returns `sqrt(x^2 + y^2)` without intermediate overflow.
#[inline]
#[must_use]
pub fn hypot<T: Float>(x: T, y: T) -> T {
    x.hypot(y)
}

/// Taylor coefficients of `cos θ - 1` in powers of `θ²`, from `θ²` up: `(-1)^n / (2n)!`.
///
/// Six terms leave a truncation error below `4e-13` for `|θ| <= pi/4`.
const COS_TAYLOR: [f64; 6] = [
    -1.0 / 2.0,
    1.0 / 24.0,
    -1.0 / 720.0,
    1.0 / 40_320.0,
    -1.0 / 3_628_800.0,
    1.0 / 479_001_600.0,
];

/// Taylor coefficients of `sin θ / θ - 1` in powers of `θ²`, from `θ²` up: `(-1)^n / (2n + 1)!`.
///
/// Five terms leave a relative truncation error below `1e-11` for `|θ| <= pi/4`.
const SIN_TAYLOR: [f64; 5] = [
    -1.0 / 6.0,
    1.0 / 120.0,
    -1.0 / 5_040.0,
    1.0 / 362_880.0,
    -1.0 / 39_916_800.0,
];

/// Returns `cos(2 pi turns)`, the cosine of an angle given in full turns.
///
/// The argument is reduced exactly to the nearest quarter turn and a remainder of at
/// most an eighth of a turn, on which Taylor polynomials in `f64` give the cosine and
/// the sine in plain multiplications and additions. The result is within one unit in
/// the last place of the exact cosine, exact at every quarter turn, and costs about a
/// quarter of `libm`'s `cosf` of `2 pi turns`: the noise's Gaussian draws take one per
/// value, several per photosite.
///
/// # Examples
///
/// ```
/// use vcb_core::math;
///
/// assert_eq!(math::cos_turns(0.5), -1.0);
/// assert_eq!(math::cos_turns(0.25), 0.0);
/// assert!((math::cos_turns(1.0 / 6.0) - 0.5).abs() < 1e-7);
/// ```
#[must_use]
pub fn cos_turns(turns: f32) -> f32 {
    let turns = f64::from(turns);
    // Both steps are exact: scaling by a power of two, and subtracting a multiple of a
    // quarter that lies within an eighth of the argument.
    let quarters = (4.0 * turns).round();
    let theta = (turns - 0.25 * quarters) * std::f64::consts::TAU;
    let quadrant = (quarters - 4.0 * (0.25 * quarters).floor()) as usize;
    let theta_sq = theta * theta;
    let cos = COS_TAYLOR
        .iter()
        .rev()
        .fold(0.0, |sum, &c| theta_sq * (c + sum))
        + 1.0;
    let sin = theta
        + theta
            * SIN_TAYLOR
                .iter()
                .rev()
                .fold(0.0, |sum, &c| theta_sq * (c + sum));
    // cos(theta + quadrant pi / 2), chosen without a branch.
    [cos, -sin, -cos, sin][quadrant & 3] as f32
}
