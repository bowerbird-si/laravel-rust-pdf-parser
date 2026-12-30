//! Error types for PDF parsing, stream filtering, font decoding and extraction.

use std::fmt;

/// The security or structural limit that was exceeded during parsing or decoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LimitKind {
    /// Raw input byte slice exceeded [`crate::Config::max_input_bytes`].
    InputBytes,
    /// Number of filter stages.
    Filters,
    /// Total structural and content tokens.
    Values,
    /// Maximum xref scan bytes.
    XRefScanBytes,
    /// Maximum total tokens.
    TotalTokens,
    /// Maximum page tokens.
    PageTokens,
    /// Maximum text decode bytes.
    TextDecodeBytes,
    /// Maximum inline image header and unsuccessful search bytes.
    InlineBytes,
    /// Maximum inline and indirect fonts per document.
    Fonts,
    /// Maximum XMP nodes across all packets per document.
    TotalXmpNodes,
    /// Maximum content bytes scanned.
    ScanBytes,
    /// Maximum page content references.
    ContentReferences,
    /// Extracted text bytes.
    TextBytes,
    /// Number of form uses.
    Forms,
    /// Single stream decoded size exceeded [`crate::Config::decode_memory_limit`].
    DecodeMemory,
    /// Cumulative decoded bytes across the document exceeded [`crate::Config::max_total_decoded_bytes`].
    TotalDecodedBytes,
    /// Container nesting exceeded [`crate::Config::max_nesting_depth`].
    NestingDepth,
    /// Cross-reference entry count exceeded [`crate::Config::max_xref_entries`].
    XrefEntries,
    /// Cross-reference `/Prev` chain depth exceeded [`crate::Config::max_xref_sections`].
    XrefSections,
    /// Indirect object count exceeded [`crate::Config::max_objects`].
    Objects,
    /// Indirect reference resolution depth exceeded [`crate::Config::max_indirection_depth`].
    IndirectionDepth,
    /// Page tree traversal depth exceeded [`crate::Config::max_page_tree_depth`].
    PageTreeDepth,
    /// Number of pages exceeded [`crate::Config::max_pages`].
    Pages,
    /// Single `beginbfrange` entry span exceeded [`crate::Config::max_bfrange_span`].
    CmapRangeSpan,
    /// Total CMap translation entries for a font exceeded [`crate::Config::max_cmap_entries`].
    CmapEntries,
    /// UTF-8 bytes in one ToUnicode destination.
    CmapTargetBytes,
    /// XMP metadata packet size exceeded [`crate::Config::max_xmp_bytes`].
    XmpBytes,
    /// XMP XML element nesting depth exceeded [`crate::Config::max_xmp_depth`].
    XmpDepth,
    /// XMP XML total node count exceeded [`crate::Config::max_xmp_nodes`].
    XmpNodes,
}

impl fmt::Display for LimitKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::ContentReferences => "max_content_references",
            Self::Fonts => "max_fonts",
            Self::TotalXmpNodes => "max_total_xmp_nodes",
            Self::ScanBytes => "max_scan_bytes",
            Self::InlineBytes => "max_inline_bytes",
            Self::TextDecodeBytes => "max_text_decode_bytes",
            Self::PageTokens => "max_page_tokens",
            Self::TotalTokens => "max_total_tokens",
            Self::XRefScanBytes => "max_xref_scan_bytes",
            Self::Values => "max_values",
            Self::Forms => "max_forms",
            Self::TextBytes => "max_text_bytes",
            Self::Filters => "max_filters",
            Self::InputBytes => "max_input_bytes",
            Self::DecodeMemory => "decode_memory_limit",
            Self::TotalDecodedBytes => "max_total_decoded_bytes",
            Self::NestingDepth => "max_nesting_depth",
            Self::XrefEntries => "max_xref_entries",
            Self::XrefSections => "max_xref_sections",
            Self::Objects => "max_objects",
            Self::IndirectionDepth => "max_indirection_depth",
            Self::Pages => "max_pages",
            Self::PageTreeDepth => "max_page_tree_depth",
            Self::CmapRangeSpan => "max_bfrange_span",
            Self::CmapTargetBytes => "cmap_target_bytes",
            Self::CmapEntries => "max_cmap_entries",
            Self::XmpBytes => "max_xmp_bytes",
            Self::XmpDepth => "max_xmp_depth",
            Self::XmpNodes => "max_xmp_nodes",
        };
        f.write_str(name)
    }
}

/// Errors returned by PDF parsing, filtering, encoding lookup, and document queries.
///
/// PHP equivalent: `\Exception` subclasses in `Smalot\PdfParser\Exception\*`.
#[derive(Debug)]
#[non_exhaustive]
pub enum PdfError {
    /// Input PDF byte slice was empty (`len == 0`).
    ///
    /// PHP equivalent: `EmptyPdfException`.
    EmptyPdf,
    /// Parser limits must be positive.
    InvalidLimit(&'static str),
    /// Input did not contain a `%PDF-` file header.
    ///
    /// PHP equivalent: `MissingPdfHeaderException`.
    MissingPdfHeader,
    /// Cross-reference table, `startxref`, or cross-reference stream was missing or malformed.
    InvalidXref(String),
    /// Classic cross-reference table was not followed by a `trailer << ... >>` dictionary.
    MissingTrailer,
    /// Trailer contained an `/Encrypt` entry and `ignore_encryption` was `false`.
    EncryptedPdf,
    /// Parsing succeeded structurally but yielded zero indirect objects.
    EmptyObjectList,
    /// Document had no `/Type /Catalog`, `/Type /Pages`, or `/Type /Page` objects.
    ///
    /// PHP equivalent: `MissingCatalogException`.
    MissingCatalog,
    /// A known PDF filter that is not implemented (`DCTDecode`, `JPXDecode`, `CCITTFaxDecode`,
    /// `JBIG2Decode`, `Crypt`) was invoked directly or with `ignore_missing_filter_decoders = false`.
    ///
    /// PHP equivalent: `NotImplementedException`.
    UnsupportedFilter(String),
    /// A supported stream filter failed to decode malformed or truncated data.
    FilterDecode {
        /// Name of the PDF filter that failed.
        filter: String,
        /// Human-readable cause of the failure.
        message: String,
    },
    /// An encoding dictionary's `/BaseEncoding` named an unknown encoding.
    ///
    /// PHP equivalent: `EncodingNotFoundException`.
    EncodingNotFound(String),
    /// An inline dictionary string was malformed.
    InvalidDictionary(String),
    /// A configured security or resource cap was exceeded.
    LimitExceeded {
        /// Which limit was exceeded.
        kind: LimitKind,
        /// Configured ceiling that was exceeded.
        limit: usize,
    },
    /// Filesystem I/O failure while reading a PDF file in [`crate::Parser::parse_file`].
    Io(std::io::Error),
}

impl fmt::Display for PdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLimit(name) => write!(f, "{name} must be positive"),
            Self::EmptyPdf => f.write_str("Empty PDF data given."),
            Self::MissingPdfHeader => f.write_str("Invalid PDF data: Missing `%PDF-` header."),
            Self::InvalidXref(msg) => f.write_str(msg),
            Self::MissingTrailer => f.write_str("Unable to find trailer"),
            Self::EncryptedPdf => f.write_str("Secured pdf file are currently not supported."),
            Self::EmptyObjectList => f.write_str("Object list not found. Possible secured file."),
            Self::MissingCatalog => f.write_str("Missing catalog."),
            Self::UnsupportedFilter(name) => {
                write!(f, "Decode {name} not implemented yet.")
            }
            Self::FilterDecode { filter, message } => {
                write!(f, "decodeFilter{filter}: {message}")
            }
            Self::EncodingNotFound(name) => {
                write!(f, "Missing encoding data for: \"{name}\".")
            }
            Self::InvalidDictionary(msg) => write!(f, "Invalid dictionary: {msg}"),
            Self::LimitExceeded { kind, limit } => {
                write!(f, "Security limit exceeded ({kind}: max {limit})")
            }
            Self::Io(err) => write!(f, "I/O error: {err}"),
        }
    }
}

impl std::error::Error for PdfError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<std::io::Error> for PdfError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}
