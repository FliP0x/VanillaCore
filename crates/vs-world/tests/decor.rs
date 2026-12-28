//! Compares decorated chunks with those that Mojang's server made.

mod common;

use vs_data::Dimension;

#[test]
fn decoration_a() {
    common::compare("decor_a.bin", false);
}

#[test]
fn decoration_b() {
    common::compare("decor_b.bin", false);
}

#[test]
fn decoration_c() {
    common::compare("decor_c.bin", false);
}

#[test]
fn nether_a() {
    common::compare_in("decor_nether_a.bin", Dimension::Nether, false);
}

#[test]
fn nether_b() {
    common::compare_in("decor_nether_b.bin", Dimension::Nether, false);
}

#[test]
fn end_a() {
    common::compare_in("decor_end_a.bin", Dimension::End, false);
}

#[test]
fn end_b() {
    common::compare_in("decor_end_b.bin", Dimension::End, false);
}
