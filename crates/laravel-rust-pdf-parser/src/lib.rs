//! Independent Rust implementation of the behaviour of `smalot/pdfparser`: PDF parsing,
//! text extraction, font decoding and metadata reading for Laravel for Rust.
//!
//! Upstream behaviour reference: <https://github.com/smalot/pdfparser> (v2.15.0, LGPL-3.0).
//!
//! ```
//! use laravel_rust_pdf_parser::{Config, Parser, PdfError};
//!
//! let parser = Parser::with_config(Config::new());
//! assert!(matches!(parser.parse_content(b""), Err(PdfError::EmptyPdf)));
//! ```

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod provider;

/// Framework-free PDF parser core crate.
pub use laravel_rust_pdf_parser_core as core;
pub use laravel_rust_pdf_parser_core::{
    AVAILABLE_FILTERS, Config, ContentCommand, DEFAULT_DECODE_MEMORY_LIMIT, DEFAULT_MAX_BFRANGE_SPAN,
    DEFAULT_MAX_CMAP_ENTRIES, DEFAULT_MAX_INDIRECTION_DEPTH, DEFAULT_MAX_INPUT_BYTES,
    DEFAULT_MAX_NESTING_DEPTH, DEFAULT_MAX_OBJECTS, DEFAULT_MAX_PAGE_TREE_DEPTH,
    DEFAULT_MAX_TOTAL_DECODED_BYTES, DEFAULT_MAX_XMP_BYTES, DEFAULT_MAX_XMP_DEPTH, DEFAULT_MAX_XMP_NODES,
    DEFAULT_MAX_XREF_ENTRIES, DEFAULT_MAX_XREF_SECTIONS, DEFAULT_PDF_WHITESPACES,
    DEFAULT_PDF_WHITESPACES_REGEX, DecodeParams, Document, Element, Encoding, FilterHelper, Font,
    FontSubtype, Header, LimitKind, MetadataValue, ObjectId, ObjectKind, Page, Parser, PdfDate, PdfError,
    PdfObject, TextMatrixEntry, TextOperand, ToUnicodeCMap, TypeIndex, convert_pdf_doc_to_utf8,
    decode_entities, decode_hexadecimal, decode_octal, decode_unicode, extract_xmp_metadata, uchr,
};
pub use provider::{PdfParserConfig, PdfParserServiceProvider};

/// The version of this crate.
///
/// ```
/// assert!(!laravel_rust_pdf_parser::version().is_empty());
/// ```
#[must_use]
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
