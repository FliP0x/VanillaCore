//! `java.lang.Math` functions with Java's exact results on x86-64.
//!
//! `log`, `sin`, `cos` and `pow` run routines by Intel (BSD licence) that give the same results as the Java VM. They use the CPU's
//! approximate `rcpps` instruction, as Java does, so reference answers should be generated on
//! the machine that runs the tests. The other functions match the `libm` crate.

use crate::intel_libm::*;

pub fn log(x: f64) -> f64 {
    vcm_log(x)
}

pub fn sin(x: f64) -> f64 {
    vcm_sin(x)
}

pub fn cos(x: f64) -> f64 {
    vcm_cos(x)
}

pub fn pow(x: f64, y: f64) -> f64 {
    // Java wants no number here, where C wants 1.
    if y.is_nan() || x.abs() == 1.0 && y.is_infinite() {
        return f64::NAN;
    }
    // Java does these two in its own way.
    if y == 2.0 {
        return x * x;
    }
    if y == 0.5 && x >= 0.0 {
        return if x == 0.0 { 0.0 } else { x.sqrt() };
    }
    vcm_pow(x, y)
}

pub fn asin(x: f64) -> f64 {
    libm::asin(x)
}

pub fn acos(x: f64) -> f64 {
    libm::acos(x)
}

pub fn atan2(y: f64, x: f64) -> f64 {
    libm::atan2(y, x)
}
