//! Independent Rust implementation of the behaviour of smalot/pdfparser: PDF parsing, text extraction, font decoding and metadata reading for Laravel for Rust.
//!
//! Upstream: <https://github.com/smalot/pdfparser>
//!
//! ```
//! assert_eq!(laravel_rust_pdf_parser::version(), env!("CARGO_PKG_VERSION"));
//! ```
#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// The version of this crate.
///
/// ```
/// assert!(!laravel_rust_pdf_parser::version().is_empty());
/// ```
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    #[test]
    fn version_is_set() {
        assert_eq!(super::version(), env!("CARGO_PKG_VERSION"));
    }
}
