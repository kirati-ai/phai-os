//! The names of C (ISO C17 7.12) for tools/libr.sh, which makes the archive our programs are linked with.
macro_rules! names {
    ($t:ty: $($n:ident($($a:ident),*);)*) => { $(
        #[no_mangle]
        pub extern "C" fn $n($($a: $t),*) -> $t {
            crate::$n($($a),*)
        }
    )* };
}
names! { f64:
    sin(x); cos(x); tan(x); asin(x); acos(x); atan(x); sinh(x); cosh(x); tanh(x); exp(x); exp2(x); expm1(x); log(x); log2(x);
    log10(x); log1p(x); cbrt(x); floor(x); ceil(x); trunc(x); round(x); rint(x); sqrt(x); atan2(x, y); pow(x, y); fmod(x, y);
    hypot(x, y); fma(x, y, z); acosh(x); asinh(x); atanh(x);
}
names! { f32:
    sinf(x); cosf(x); tanf(x); asinf(x); acosf(x); atanf(x); sinhf(x); coshf(x); tanhf(x); expf(x); exp2f(x); expm1f(x); logf(x);
    log2f(x); log10f(x); log1pf(x); cbrtf(x); floorf(x); ceilf(x); truncf(x); roundf(x); rintf(x); sqrtf(x); atan2f(x, y);
    powf(x, y); fmodf(x, y); hypotf(x, y); fmaf(x, y, z); acoshf(x); asinhf(x); atanhf(x);
}
