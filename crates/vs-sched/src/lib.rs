//! Runs independent parts of the world in parallel without changing the result.
//!
//! [`islands`] decides what is independent, [`pool`] runs it, [`profile`] measures it.

pub mod cpu;
pub mod islands;
pub mod pool;
pub mod profile;
