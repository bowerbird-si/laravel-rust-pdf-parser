//! Parser configuration and security limits.
//!
//! PHP equivalent: `Smalot\PdfParser\Config` and `Parser::__construct($cfg, $config)`.

/// Default single-stream decode memory cap (32 MiB).
pub const DEFAULT_DECODE_MEMORY_LIMIT: usize = 32 * 1024 * 1024;
/// Default cumulative per-document decoded memory cap (128 MiB).
pub const DEFAULT_MAX_TOTAL_DECODED_BYTES: usize = 128 * 1024 * 1024;
/// Default raw PDF input size cap (128 MiB).
pub const DEFAULT_MAX_INPUT_BYTES: usize = 128 * 1024 * 1024;
/// Default container nesting depth cap (matches PHP `Config::DEFAULT_MAX_NESTING_DEPTH`).
pub const DEFAULT_MAX_NESTING_DEPTH: usize = 5000;
/// Default maximum cross-reference entries per document.
pub const DEFAULT_MAX_XREF_ENTRIES: usize = 1_000_000;
/// Default maximum indirect objects per document (including compressed object streams).
pub const DEFAULT_MAX_OBJECTS: usize = 150_000;
/// Default maximum `/Prev` cross-reference section chain hops.
pub const DEFAULT_MAX_XREF_SECTIONS: usize = 1024;
/// Default maximum indirect reference resolution hops.
pub const DEFAULT_MAX_INDIRECTION_DEPTH: usize = 64;
/// Default maximum `/Pages` tree traversal depth.
pub const DEFAULT_MAX_PAGE_TREE_DEPTH: usize = 1024;
/// Maximum number of pages collected by default.
pub const DEFAULT_MAX_PAGES: usize = 100_000;
/// Default maximum `beginbfrange` span in a `ToUnicode` CMap.
pub const DEFAULT_MAX_BFRANGE_SPAN: usize = 65_536;
/// Default maximum total CMap entries and widths per document.
pub const DEFAULT_MAX_CMAP_ENTRIES: usize = 524_288;
/// Default maximum XMP metadata packet size (4 MiB).
pub const DEFAULT_MAX_XMP_BYTES: usize = 4 * 1024 * 1024;
/// Default maximum XMP XML element nesting depth.
pub const DEFAULT_MAX_XMP_DEPTH: usize = 128;
/// Default maximum total XMP metadata nodes extracted per packet.
pub const DEFAULT_MAX_XMP_NODES: usize = 10_000;
/// Default PDF whitespace bytes (`NUL`, `HT`, `LF`, `FF`, `CR`, `SP`).
pub const DEFAULT_PDF_WHITESPACES: &[u8] = b"\0\t\n\x0C\r ";
/// Default PDF whitespace regex character class.
pub const DEFAULT_PDF_WHITESPACES_REGEX: &str = r"[\0\t\n\f\r ]";

/// Configuration for [`crate::Parser`] and [`crate::Document`].
///
/// Mirrors `Smalot\PdfParser\Config` and `Parser::__construct($cfg, $config)` while applying
/// bounded memory and structural limits by default to protect against decompression bombs and
/// crafted PDFs. Pass `0` to `with_decode_memory_limit`, `with_max_total_decoded_bytes`, or
/// `with_max_input_bytes` only for trusted local inputs that explicitly opt out of a cap.
///
/// ```
/// use laravel_rust_pdf_parser_core::Config;
///
/// let config = Config::new()
///     .with_font_space_limit(-60)
///     .with_retain_image_content(false)
///     .with_decode_memory_limit(16 * 1024 * 1024);
///
/// assert_eq!(config.font_space_limit(), -60);
/// assert!(!config.retain_image_content());
/// assert_eq!(config.decode_memory_limit(), 16 * 1024 * 1024);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    font_space_limit: i32,
    horizontal_offset: String,
    pdf_whitespaces: Vec<u8>,
    pdf_whitespaces_regex: String,
    retain_image_content: bool,
    decode_memory_limit: usize,
    max_total_decoded_bytes: usize,
    max_input_bytes: usize,
    max_nesting_depth: usize,
    data_tm_font_info: bool,
    ignore_encryption: bool,
    ignore_filter_decoding_errors: bool,
    ignore_missing_filter_decoders: bool,
    max_xref_entries: usize,
    max_objects: usize,
    max_xref_sections: usize,
    max_indirection_depth: usize,
    max_page_tree_depth: usize,
    max_values: usize,
    max_page_tokens: usize,
    max_content_references: usize,
    max_text_decode_bytes: usize,
    max_fonts: usize,
    max_total_xmp_nodes: usize,
    max_scan_bytes: usize,
    max_inline_bytes: usize,
    max_forms: usize,
    max_total_tokens: usize,
    max_pages: usize,
    max_bfrange_span: usize,
    max_cmap_entries: usize,
    max_xmp_bytes: usize,
    max_xmp_depth: usize,
    max_xmp_nodes: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self::new()
    }
}

impl Config {
    /// Validates the configured document limits.
    pub fn validate(&self) -> Result<(), crate::PdfError> {
        for (name, value) in [
            ("decode_memory_limit", self.decode_memory_limit),
            ("max_total_decoded_bytes", self.max_total_decoded_bytes),
            ("max_input_bytes", self.max_input_bytes),
            ("max_nesting_depth", self.max_nesting_depth),
            ("max_xref_entries", self.max_xref_entries),
            ("max_objects", self.max_objects),
            ("max_xref_sections", self.max_xref_sections),
            ("max_indirection_depth", self.max_indirection_depth),
            ("max_page_tree_depth", self.max_page_tree_depth),
            ("max_values", self.max_values),
            ("max_page_tokens", self.max_page_tokens),
            ("max_content_references", self.max_content_references),
            ("max_text_decode_bytes", self.max_text_decode_bytes),
            ("max_fonts", self.max_fonts),
            ("max_total_xmp_nodes", self.max_total_xmp_nodes),
            ("max_scan_bytes", self.max_scan_bytes),
            ("max_inline_bytes", self.max_inline_bytes),
            ("max_forms", self.max_forms),
            ("max_total_tokens", self.max_total_tokens),
            ("max_pages", self.max_pages),
            ("max_bfrange_span", self.max_bfrange_span),
            ("max_cmap_entries", self.max_cmap_entries),
            ("max_xmp_bytes", self.max_xmp_bytes),
            ("max_xmp_depth", self.max_xmp_depth),
            ("max_xmp_nodes", self.max_xmp_nodes),
        ] {
            if value == 0 {
                return Err(crate::PdfError::InvalidLimit(name));
            }
        }
        Ok(())
    }
    /// Creates a new configuration with safe default limits.
    ///
    /// PHP equivalent: `new Config()`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            font_space_limit: -50,
            horizontal_offset: " ".to_owned(),
            pdf_whitespaces: DEFAULT_PDF_WHITESPACES.to_vec(),
            pdf_whitespaces_regex: DEFAULT_PDF_WHITESPACES_REGEX.to_owned(),
            retain_image_content: true,
            decode_memory_limit: DEFAULT_DECODE_MEMORY_LIMIT,
            max_total_decoded_bytes: DEFAULT_MAX_TOTAL_DECODED_BYTES,
            max_input_bytes: DEFAULT_MAX_INPUT_BYTES,
            max_nesting_depth: DEFAULT_MAX_NESTING_DEPTH,
            data_tm_font_info: false,
            ignore_encryption: false,
            ignore_filter_decoding_errors: true,
            ignore_missing_filter_decoders: true,
            max_xref_entries: DEFAULT_MAX_XREF_ENTRIES,
            max_objects: DEFAULT_MAX_OBJECTS,
            max_xref_sections: DEFAULT_MAX_XREF_SECTIONS,
            max_indirection_depth: DEFAULT_MAX_INDIRECTION_DEPTH,
            max_page_tree_depth: DEFAULT_MAX_PAGE_TREE_DEPTH,
            max_values: 700_000,
            max_page_tokens: 1_000_000,
            max_content_references: 1_000_000,
            max_text_decode_bytes: 128 << 20,
            max_fonts: 20_000,
            max_total_xmp_nodes: 100_000,
            max_scan_bytes: 268_435_456,
            max_inline_bytes: 33_554_432,
            max_forms: 100_000,
            max_total_tokens: 14_000_000,
            max_pages: DEFAULT_MAX_PAGES,
            max_bfrange_span: DEFAULT_MAX_BFRANGE_SPAN,
            max_cmap_entries: DEFAULT_MAX_CMAP_ENTRIES,
            max_xmp_bytes: DEFAULT_MAX_XMP_BYTES,
            max_xmp_depth: DEFAULT_MAX_XMP_DEPTH,
            max_xmp_nodes: DEFAULT_MAX_XMP_NODES,
        }
    }

    /// Threshold in thousandths of a text-space unit for inserting spaces in `TJ` arrays.
    ///
    /// PHP equivalent: `Config::getFontSpaceLimit()` (default `-50`).
    #[must_use]
    pub fn font_space_limit(&self) -> i32 {
        self.font_space_limit
    }

    /// Sets [`Self::font_space_limit`].
    ///
    /// PHP equivalent: `Config::setFontSpaceLimit(int $limit)`.
    #[must_use]
    pub fn with_font_space_limit(mut self, limit: i32) -> Self {
        self.font_space_limit = limit;
        self
    }

    /// Horizontal offset separator string stored in configuration.
    ///
    /// PHP equivalent: `Config::getHorizontalOffset()` (default `" "`).
    #[must_use]
    pub fn horizontal_offset(&self) -> &str {
        &self.horizontal_offset
    }

    /// Sets [`Self::horizontal_offset`].
    ///
    /// PHP equivalent: `Config::setHorizontalOffset(string $offset)`.
    #[must_use]
    pub fn with_horizontal_offset(mut self, offset: impl Into<String>) -> Self {
        self.horizontal_offset = offset.into();
        self
    }

    /// Bytes treated as PDF white-space when scanning xref headers and tokens.
    ///
    /// PHP equivalent: `Config::getPdfWhitespaces()` (default `"\0\t\n\f\r "`).
    #[must_use]
    pub fn pdf_whitespaces(&self) -> &[u8] {
        &self.pdf_whitespaces
    }

    /// Sets [`Self::pdf_whitespaces`].
    ///
    /// PHP equivalent: `Config::setPdfWhitespaces(string $whitespaces)`.
    #[must_use]
    pub fn with_pdf_whitespaces(mut self, whitespaces: impl Into<Vec<u8>>) -> Self {
        self.pdf_whitespaces = whitespaces.into();
        self
    }

    /// Pattern equivalent of PDF white-space bytes for header matching.
    ///
    /// PHP equivalent: `Config::getPdfWhitespacesRegex()` (default `"[\\0\\t\\n\\f\\r ]"`).
    #[must_use]
    pub fn pdf_whitespaces_regex(&self) -> &str {
        &self.pdf_whitespaces_regex
    }

    /// Sets [`Self::pdf_whitespaces_regex`].
    ///
    /// PHP equivalent: `Config::setPdfWhitespacesRegex(string $regex)`.
    #[must_use]
    pub fn with_pdf_whitespaces_regex(mut self, regex: impl Into<String>) -> Self {
        self.pdf_whitespaces_regex = regex.into();
        self
    }

    /// Whether `/Type /XObject /Subtype /Image` stream bytes are retained in memory.
    ///
    /// PHP equivalent: `Config::getRetainImageContent()` (default `true`).
    #[must_use]
    pub fn retain_image_content(&self) -> bool {
        self.retain_image_content
    }

    /// Sets [`Self::retain_image_content`].
    ///
    /// PHP equivalent: `Config::setRetainImageContent(bool $retain)`.
    #[must_use]
    pub fn with_retain_image_content(mut self, retain: bool) -> Self {
        self.retain_image_content = retain;
        self
    }

    /// Maximum decompressed byte length allowed for a single stream.
    ///
    /// PHP equivalent: `Config::getDecodeMemoryLimit()`. Defaults to 32 MiB here (PHP defaults to `0`).
    #[must_use]
    pub fn decode_memory_limit(&self) -> usize {
        self.decode_memory_limit
    }

    /// Sets [`Self::decode_memory_limit`].
    ///
    /// PHP equivalent: `Config::setDecodeMemoryLimit(int $limit)`.
    #[must_use]
    pub fn with_decode_memory_limit(mut self, limit: usize) -> Self {
        self.decode_memory_limit = limit;
        self
    }

    /// Maximum cumulative decoded bytes including names resolved in filter arrays.
    ///
    /// Defaults to 128 MiB.
    #[must_use]
    pub fn max_total_decoded_bytes(&self) -> usize {
        self.max_total_decoded_bytes
    }

    /// Sets [`Self::max_total_decoded_bytes`].
    #[must_use]
    pub fn with_max_total_decoded_bytes(mut self, limit: usize) -> Self {
        self.max_total_decoded_bytes = limit;
        self
    }

    /// Maximum raw input PDF byte length.
    ///
    /// Defaults to 128 MiB.
    #[must_use]
    pub fn max_input_bytes(&self) -> usize {
        self.max_input_bytes
    }

    /// Sets [`Self::max_input_bytes`].
    #[must_use]
    pub fn with_max_input_bytes(mut self, limit: usize) -> Self {
        self.max_input_bytes = limit;
        self
    }

    /// Maximum nesting depth for PDF arrays `[...]` and dictionaries `<< ... >>`.
    ///
    /// PHP equivalent: `Config::getMaxNestingDepth()` (default `5000`).
    #[must_use]
    pub fn max_nesting_depth(&self) -> usize {
        self.max_nesting_depth
    }

    /// Sets [`Self::max_nesting_depth`].
    ///
    /// PHP equivalent: `Config::setMaxNestingDepth(int $depth)`.
    #[must_use]
    pub fn with_max_nesting_depth(mut self, depth: usize) -> Self {
        self.max_nesting_depth = depth;
        self
    }

    /// Whether [`crate::Page::get_data_tm`] includes font resource ID and font size on entries.
    ///
    /// PHP equivalent: `Config::getDataTmFontInfoHasToBeIncluded()` (default `false`).
    #[must_use]
    pub fn data_tm_font_info(&self) -> bool {
        self.data_tm_font_info
    }

    /// Sets [`Self::data_tm_font_info`].
    ///
    /// PHP equivalent: `Config::setDataTmFontInfoHasToBeIncluded(bool $include)`.
    #[must_use]
    pub fn with_data_tm_font_info(mut self, include: bool) -> Self {
        self.data_tm_font_info = include;
        self
    }

    /// Whether to bypass trailer `/Encrypt` rejection.
    ///
    /// PHP equivalent: `Config::getIgnoreEncryption()` (default `false`).
    #[must_use]
    pub fn ignore_encryption(&self) -> bool {
        self.ignore_encryption
    }

    /// Sets [`Self::ignore_encryption`].
    ///
    /// PHP equivalent: `Config::setIgnoreEncryption(bool $ignore)`.
    #[must_use]
    pub fn with_ignore_encryption(mut self, ignore: bool) -> Self {
        self.ignore_encryption = ignore;
        self
    }

    /// Whether supported filter decoding errors are swallowed during document parsing.
    ///
    /// PHP equivalent: `Parser::__construct(['ignore_filter_decoding_errors' => bool])` (default `true`).
    #[must_use]
    pub fn ignore_filter_decoding_errors(&self) -> bool {
        self.ignore_filter_decoding_errors
    }

    /// Sets [`Self::ignore_filter_decoding_errors`].
    ///
    /// PHP equivalent: `Parser::__construct(['ignore_filter_decoding_errors' => bool])`.
    #[must_use]
    pub fn with_ignore_filter_decoding_errors(mut self, ignore: bool) -> Self {
        self.ignore_filter_decoding_errors = ignore;
        self
    }

    /// Whether unsupported filter decoders are skipped during document parsing.
    ///
    /// PHP equivalent: `Parser::__construct(['ignore_missing_filter_decoders' => bool])` (default `true`).
    #[must_use]
    pub fn ignore_missing_filter_decoders(&self) -> bool {
        self.ignore_missing_filter_decoders
    }

    /// Sets [`Self::ignore_missing_filter_decoders`].
    ///
    /// PHP equivalent: `Parser::__construct(['ignore_missing_filter_decoders' => bool])`.
    #[must_use]
    pub fn with_ignore_missing_filter_decoders(mut self, ignore: bool) -> Self {
        self.ignore_missing_filter_decoders = ignore;
        self
    }

    /// Maximum total cross-reference entries allowed per document.
    #[must_use]
    pub fn max_xref_entries(&self) -> usize {
        self.max_xref_entries
    }

    /// Sets [`Self::max_xref_entries`].
    #[must_use]
    pub fn with_max_xref_entries(mut self, limit: usize) -> Self {
        self.max_xref_entries = limit;
        self
    }

    /// Maximum total indirect objects allowed per document.
    #[must_use]
    pub fn max_objects(&self) -> usize {
        self.max_objects
    }

    /// Sets [`Self::max_objects`] (default 150,000).
    #[must_use]
    pub fn with_max_objects(mut self, limit: usize) -> Self {
        self.max_objects = limit;
        self
    }

    /// Maximum `/Prev` cross-reference section chain hops.
    #[must_use]
    pub fn max_xref_sections(&self) -> usize {
        self.max_xref_sections
    }

    /// Sets [`Self::max_xref_sections`].
    #[must_use]
    pub fn with_max_xref_sections(mut self, limit: usize) -> Self {
        self.max_xref_sections = limit;
        self
    }

    /// Maximum indirect reference resolution depth.
    #[must_use]
    pub fn max_indirection_depth(&self) -> usize {
        self.max_indirection_depth
    }

    /// Sets [`Self::max_indirection_depth`].
    #[must_use]
    pub fn with_max_indirection_depth(mut self, limit: usize) -> Self {
        self.max_indirection_depth = limit;
        self
    }

    /// Maximum number of pages returned by a document traversal.
    #[must_use]
    pub fn max_pages(&self) -> usize {
        self.max_pages
    }

    /// Sets the page count limit, for example `Config::default().with_max_pages(50)`.
    #[must_use]
    pub fn with_max_pages(mut self, limit: usize) -> Self {
        self.max_pages = limit;
        self
    }

    /// Maximum `/Pages` tree traversal depth.
    #[must_use]
    pub fn max_page_tree_depth(&self) -> usize {
        self.max_page_tree_depth
    }

    /// Sets [`Self::max_page_tree_depth`].
    #[must_use]
    pub fn with_max_page_tree_depth(mut self, limit: usize) -> Self {
        self.max_page_tree_depth = limit;
        self
    }

    /// Maximum span of a single `beginbfrange` entry in a `ToUnicode` CMap.
    #[must_use]
    pub fn max_bfrange_span(&self) -> usize {
        self.max_bfrange_span
    }

    /// Sets [`Self::max_bfrange_span`].
    #[must_use]
    pub fn with_max_bfrange_span(mut self, limit: usize) -> Self {
        self.max_bfrange_span = limit;
        self
    }

    /// Maximum total CMap entries and widths per document.
    #[must_use]
    pub fn max_cmap_entries(&self) -> usize {
        self.max_cmap_entries
    }

    /// Sets [`Self::max_cmap_entries`].
    #[must_use]
    pub fn with_max_cmap_entries(mut self, limit: usize) -> Self {
        self.max_cmap_entries = limit;
        self
    }

    /// Maximum XMP metadata stream size in bytes.
    #[must_use]
    pub fn max_xmp_bytes(&self) -> usize {
        self.max_xmp_bytes
    }

    /// Sets [`Self::max_xmp_bytes`].
    #[must_use]
    pub fn with_max_xmp_bytes(mut self, limit: usize) -> Self {
        self.max_xmp_bytes = limit;
        self
    }

    /// Maximum XMP XML element nesting depth.
    #[must_use]
    pub fn max_xmp_depth(&self) -> usize {
        self.max_xmp_depth
    }

    /// Sets [`Self::max_xmp_depth`].
    #[must_use]
    pub fn with_max_xmp_depth(mut self, limit: usize) -> Self {
        self.max_xmp_depth = limit;
        self
    }

    /// Maximum total XMP metadata nodes extracted per packet.
    #[must_use]
    pub fn max_xmp_nodes(&self) -> usize {
        self.max_xmp_nodes
    }

    /// Sets [`Self::max_xmp_nodes`].
    #[must_use]
    pub fn with_max_xmp_nodes(mut self, limit: usize) -> Self {
        self.max_xmp_nodes = limit;
        self
    }

    /// Returns `true` if `byte` is configured as a PDF white-space byte.
    #[must_use]
    pub fn is_whitespace(&self, byte: u8) -> bool {
        self.pdf_whitespaces.contains(&byte)
    }
}

impl Config {
    /// Returns the limit on parsed object values.
    #[must_use]
    pub fn max_values(&self) -> usize {
        self.max_values
    }
    /// Sets the limit on parsed object values (default 700_000).
    #[must_use]
    pub fn with_max_values(mut self, limit: usize) -> Self {
        self.max_values = limit;
        self
    }
}

impl Config {
    /// Returns the limit on content tokens per page.
    #[must_use]
    pub fn max_page_tokens(&self) -> usize {
        self.max_page_tokens
    }
    /// Sets the limit on content tokens per page (default 1_000_000).
    #[must_use]
    pub fn with_max_page_tokens(mut self, limit: usize) -> Self {
        self.max_page_tokens = limit;
        self
    }
}

impl Config {
    /// Returns the limit on content tokens per document text call.
    #[must_use]
    pub fn max_total_tokens(&self) -> usize {
        self.max_total_tokens
    }
    /// Sets the limit on content tokens per document text call (default 14_000_000).
    #[must_use]
    pub fn with_max_total_tokens(mut self, limit: usize) -> Self {
        self.max_total_tokens = limit;
        self
    }
}

impl Config {
    /// Returns the limit on page content references.
    #[must_use]
    pub fn max_content_references(&self) -> usize {
        self.max_content_references
    }
    /// Sets the limit on page content references.
    #[must_use]
    pub fn with_max_content_references(mut self, limit: usize) -> Self {
        self.max_content_references = limit;
        self
    }
}

impl Config {
    /// Returns the limit on inline and indirect fonts per document (default 20_000).
    #[must_use]
    pub fn max_fonts(&self) -> usize {
        self.max_fonts
    }
    /// Sets the limit on inline and indirect fonts per document (default 20_000).
    #[must_use]
    pub fn with_max_fonts(mut self, limit: usize) -> Self {
        self.max_fonts = limit;
        self
    }
}
impl Config {
    /// Returns the limit on XMP nodes across all packets per document (default 100_000).
    #[must_use]
    pub fn max_total_xmp_nodes(&self) -> usize {
        self.max_total_xmp_nodes
    }
    /// Sets the limit on XMP nodes across all packets per document (default 100_000).
    #[must_use]
    pub fn with_max_total_xmp_nodes(mut self, limit: usize) -> Self {
        self.max_total_xmp_nodes = limit;
        self
    }
}
impl Config {
    /// Returns the limit on content bytes scanned.
    #[must_use]
    pub fn max_scan_bytes(&self) -> usize {
        self.max_scan_bytes
    }
    /// Sets the limit on content bytes scanned.
    #[must_use]
    pub fn with_max_scan_bytes(mut self, limit: usize) -> Self {
        self.max_scan_bytes = limit;
        self
    }
}

impl Config {
    /// Returns the limit on inline image header and unsuccessful search bytes.
    #[must_use]
    pub fn max_inline_bytes(&self) -> usize {
        self.max_inline_bytes
    }
    /// Sets the limit on inline image header and unsuccessful search bytes.
    #[must_use]
    pub fn with_max_inline_bytes(mut self, limit: usize) -> Self {
        self.max_inline_bytes = limit;
        self
    }
}

impl Config {
    /// Returns the limit on form visits.
    #[must_use]
    pub fn max_forms(&self) -> usize {
        self.max_forms
    }
    /// Sets the limit on form visits.
    #[must_use]
    pub fn with_max_forms(mut self, limit: usize) -> Self {
        self.max_forms = limit;
        self
    }
}

impl Config {
    /// Returns the cumulative input and output allowance for decoding text.
    #[must_use]
    pub fn max_text_decode_bytes(&self) -> usize {
        self.max_text_decode_bytes
    }
    /// Sets the cumulative input and output allowance for decoding text.
    #[must_use]
    pub fn with_max_text_decode_bytes(mut self, n: usize) -> Self {
        self.max_text_decode_bytes = n;
        self
    }
}
