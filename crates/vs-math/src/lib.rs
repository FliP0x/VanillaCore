//! Arithmetic, random numbers and hash ordering that match the Java server bit for bit.
//!
//! `tests/oracle.rs` checks this crate against values produced by Mojang's own classes.

#[cfg(not(target_arch = "x86_64"))]
compile_error!("vs-math reproduces the x86-64 results of Java and needs an x86-64 target");

pub mod hash;
pub mod java;
mod intel_libm;
pub mod mth;
pub mod random;
