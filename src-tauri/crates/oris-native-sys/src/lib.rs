//! Native platform bridge linkage crate.
//!
//! All Swift/C++/OpenCV compilation and linker flags live in this crate's `build.rs`
//! so `oris-desktop` only relinks against the cached archives when Rust code changes.

/// Referenceable marker to guarantee rustc links `oris-native-sys` and its native archives.
#[inline]
pub fn link_anchor() {}
