//! Independent Rust implementation of the behaviour of `smalot/pdfparser`: framework-free PDF
//! parsing, text extraction, font decoding, stream filtering, and metadata reading.
//!
//! Upstream behaviour reference: <https://github.com/smalot/pdfparser> (v2.15.0, LGPL-3.0).
//! This crate is an independent MIT-licensed implementation written from public specifications
//! (ISO 32000-1, Adobe CMap TN #5014, RFC 1950/1951/2083, ISO 16684-1) and observed outputs.
//!
//! ```
//! use laravel_rust_pdf_parser_core::{Config, FilterHelper, Parser, PdfError};
//!
//! let parser = Parser::with_config(Config::new());
//! assert!(matches!(parser.parse_content(b""), Err(PdfError::EmptyPdf)));
//! assert_eq!(FilterHelper::decode_filter("ASCIIHexDecode", b"4869>", 1024).unwrap(), b"Hi");
//! ```

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod budget;
pub mod cmap;
pub mod config;
pub mod content;
pub mod date;
pub mod document;
pub mod element;
pub mod encoding;
pub mod error;
pub mod filters;
pub mod font;
pub mod lexer;
pub mod object;
pub mod page;
pub mod parser;
pub mod xmp;
mod xref;

pub use cmap::ToUnicodeCMap;
pub use config::{
    Config, DEFAULT_DECODE_MEMORY_LIMIT, DEFAULT_MAX_BFRANGE_SPAN, DEFAULT_MAX_CMAP_ENTRIES,
    DEFAULT_MAX_INDIRECTION_DEPTH, DEFAULT_MAX_INPUT_BYTES, DEFAULT_MAX_NESTING_DEPTH, DEFAULT_MAX_OBJECTS,
    DEFAULT_MAX_PAGE_TREE_DEPTH, DEFAULT_MAX_PAGES, DEFAULT_MAX_TOTAL_DECODED_BYTES, DEFAULT_MAX_XMP_BYTES,
    DEFAULT_MAX_XMP_DEPTH, DEFAULT_MAX_XMP_NODES, DEFAULT_MAX_XREF_ENTRIES, DEFAULT_MAX_XREF_SECTIONS,
    DEFAULT_PDF_WHITESPACES, DEFAULT_PDF_WHITESPACES_REGEX,
};
pub use content::{ContentCommand, TextMatrixEntry};
pub use date::PdfDate;
pub use document::{Document, TypeIndex};
pub use element::{Element, Header, MetadataValue, ObjectId};
pub use encoding::{Encoding, convert_pdf_doc_to_utf8};
pub use error::{LimitKind, PdfError};
pub use filters::{AVAILABLE_FILTERS, DecodeParams, FilterHelper};
pub use font::{
    Font, FontSubtype, TextOperand, decode_entities, decode_hexadecimal, decode_octal, decode_unicode, uchr,
};
pub use object::{ObjectKind, PdfObject};
pub use page::Page;
pub use parser::Parser;
pub use xmp::extract_xmp_metadata;

/// The version of this crate.
///
/// ```
/// assert!(!laravel_rust_pdf_parser_core::version().is_empty());
/// ```
#[must_use]
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
