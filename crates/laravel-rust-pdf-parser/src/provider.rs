//! Laravel for Rust service provider and configuration section for PDF parsing.

use laravel::config::{Config as LaravelConfig, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;
use laravel_rust_pdf_parser_core::{
    Config, DEFAULT_DECODE_MEMORY_LIMIT, DEFAULT_MAX_INPUT_BYTES, DEFAULT_MAX_NESTING_DEPTH,
    DEFAULT_MAX_PAGES, DEFAULT_MAX_TOTAL_DECODED_BYTES, Parser,
};

/// Laravel configuration section for the PDF parser (`pdf_parser.*`).
///
/// Populated from `PDF_PARSER_*` environment variables by [`PdfParserServiceProvider`] and
/// overridable via `config.section_mut::<PdfParserConfig>()` in application bootstrap.
///
/// PHP equivalent: `Smalot\PdfParser\Config` and `Parser::__construct($cfg, $config)`.
///
/// ```
/// use laravel_rust_pdf_parser::PdfParserConfig;
///
/// let cfg = PdfParserConfig::default();
/// assert_eq!(cfg.font_space_limit, -50);
/// assert!(cfg.retain_image_content);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdfParserConfig {
    /// Threshold in thousandths of a text-space unit for inserting spaces in `TJ` arrays (`-50`).
    pub font_space_limit: i32,
    /// Horizontal offset separator string (`" "`).
    pub horizontal_offset: String,
    /// Whether `/Type /XObject /Subtype /Image` stream bytes are retained (`true`).
    pub retain_image_content: bool,
    /// Per-stream decoded memory cap in bytes (default 32 MiB).
    pub decode_memory_limit: usize,
    /// Per-document cumulative decoded memory cap in bytes (default 128 MiB).
    pub max_total_decoded_bytes: usize,
    /// Maximum raw PDF input size in bytes (default 128 MiB).
    pub max_input_bytes: usize,
    /// Maximum number of parsed object values.
    pub max_values: usize,
    /// Maximum number of content tokens per page.
    pub max_page_tokens: usize,
    /// Maximum number of content tokens per document text call.
    pub max_total_tokens: usize,
    /// Maximum page content references.
    pub max_content_references: usize,
    /// Maximum input and output bytes across text decoding attempts.
    pub max_text_decode_bytes: usize,
    /// Maximum inline and indirect fonts per document.
    pub max_fonts: usize,
    /// Maximum XMP nodes across all packets per document.
    pub max_total_xmp_nodes: usize,
    /// Maximum content bytes scanned.
    pub max_scan_bytes: usize,
    /// Maximum inline image header and unsuccessful search bytes.
    pub max_inline_bytes: usize,
    /// Maximum form visits.
    pub max_forms: usize,
    /// Maximum number of pages collected in a document.
    pub max_pages: usize,
    /// Maximum nested array/dictionary depth (`5000`).
    pub max_nesting_depth: usize,
    /// Include font resource ID and size in `Page::get_data_tm()` (`false`).
    pub data_tm_font_info: bool,
    /// Bypass trailer `/Encrypt` rejection (`false`).
    pub ignore_encryption: bool,
    /// Tolerate stream filter decoding errors (`true`).
    pub ignore_filter_decoding_errors: bool,
    /// Skip unimplemented stream filter decoders (`true`).
    pub ignore_missing_filter_decoders: bool,
}

impl Default for PdfParserConfig {
    fn default() -> Self {
        Self {
            font_space_limit: -50,
            horizontal_offset: " ".to_owned(),
            retain_image_content: true,
            decode_memory_limit: DEFAULT_DECODE_MEMORY_LIMIT,
            max_total_decoded_bytes: DEFAULT_MAX_TOTAL_DECODED_BYTES,
            max_input_bytes: DEFAULT_MAX_INPUT_BYTES,
            max_values: Config::default().max_values(),
            max_page_tokens: Config::default().max_page_tokens(),
            max_total_tokens: Config::default().max_total_tokens(),
            max_content_references: Config::default().max_content_references(),
            max_text_decode_bytes: Config::default().max_text_decode_bytes(),
            max_fonts: Config::default().max_fonts(),
            max_total_xmp_nodes: Config::default().max_total_xmp_nodes(),
            max_scan_bytes: Config::default().max_scan_bytes(),
            max_inline_bytes: Config::default().max_inline_bytes(),
            max_forms: Config::default().max_forms(),
            max_pages: DEFAULT_MAX_PAGES,
            max_nesting_depth: DEFAULT_MAX_NESTING_DEPTH,
            data_tm_font_info: false,
            ignore_encryption: false,
            ignore_filter_decoding_errors: true,
            ignore_missing_filter_decoders: true,
        }
    }
}

impl PdfParserConfig {
    /// Converts this Laravel configuration section into a core [`Config`].
    #[must_use]
    pub fn to_core_config(&self) -> Config {
        Config::new()
            .with_font_space_limit(self.font_space_limit)
            .with_horizontal_offset(self.horizontal_offset.clone())
            .with_retain_image_content(self.retain_image_content)
            .with_decode_memory_limit(self.decode_memory_limit)
            .with_max_total_decoded_bytes(self.max_total_decoded_bytes)
            .with_max_input_bytes(self.max_input_bytes)
            .with_max_values(self.max_values)
            .with_max_page_tokens(self.max_page_tokens)
            .with_max_total_tokens(self.max_total_tokens)
            .with_max_content_references(self.max_content_references)
            .with_max_text_decode_bytes(self.max_text_decode_bytes)
            .with_max_fonts(self.max_fonts)
            .with_max_total_xmp_nodes(self.max_total_xmp_nodes)
            .with_max_scan_bytes(self.max_scan_bytes)
            .with_max_inline_bytes(self.max_inline_bytes)
            .with_max_forms(self.max_forms)
            .with_max_pages(self.max_pages)
            .with_max_nesting_depth(self.max_nesting_depth)
            .with_data_tm_font_info(self.data_tm_font_info)
            .with_ignore_encryption(self.ignore_encryption)
            .with_ignore_filter_decoding_errors(self.ignore_filter_decoding_errors)
            .with_ignore_missing_filter_decoders(self.ignore_missing_filter_decoders)
    }
}

/// Registers [`PdfParserConfig`] and binds a singleton [`Parser`] in the Laravel for Rust container.
///
/// ```
/// use laravel::Application;
/// use laravel_rust_pdf_parser::PdfParserServiceProvider;
///
/// let _builder = Application::configure().with_providers(|providers| {
///     providers.add(PdfParserServiceProvider);
/// });
/// ```
#[derive(Clone, Copy, Debug, Default)]
pub struct PdfParserServiceProvider;

impl ServiceProvider for PdfParserServiceProvider {
    fn config(&self, config: &mut LaravelConfig, env: &Env) {
        let mut section = PdfParserConfig::default();
        if let Some(v) = env.get::<i32>("PDF_PARSER_FONT_SPACE_LIMIT") {
            section.font_space_limit = v;
        }
        if let Some(v) = env.get::<String>("PDF_PARSER_HORIZONTAL_OFFSET") {
            section.horizontal_offset = v;
        }
        if let Some(v) = env.get::<bool>("PDF_PARSER_RETAIN_IMAGE_CONTENT") {
            section.retain_image_content = v;
        }
        if let Some(v) = env.get::<usize>("PDF_PARSER_DECODE_MEMORY_LIMIT") {
            section.decode_memory_limit = v;
        }
        if let Some(v) = env.get::<usize>("PDF_PARSER_MAX_TOTAL_DECODED_BYTES") {
            section.max_total_decoded_bytes = v;
        }
        if let Some(v) = env.get::<usize>("PDF_PARSER_MAX_INPUT_BYTES") {
            section.max_input_bytes = v;
        }
        if let Some(v) = env.get::<usize>("PDF_PARSER_MAX_VALUES") {
            section.max_values = v;
        }
        if let Some(v) = env.get::<usize>("PDF_PARSER_MAX_PAGE_TOKENS") {
            section.max_page_tokens = v;
        }
        if let Some(v) = env.get::<usize>("PDF_PARSER_MAX_TOTAL_TOKENS") {
            section.max_total_tokens = v;
        }
        if let Some(v) = env.get::<usize>("PDF_PARSER_MAX_CONTENT_REFERENCES") {
            section.max_content_references = v;
        }
        if let Some(v) = env.get::<usize>("PDF_PARSER_MAX_TEXT_DECODE_BYTES") {
            section.max_text_decode_bytes = v;
        }
        if let Some(v) = env.get::<usize>("PDF_PARSER_MAX_FONTS") {
            section.max_fonts = v;
        }
        if let Some(v) = env.get::<usize>("PDF_PARSER_MAX_TOTAL_XMP_NODES") {
            section.max_total_xmp_nodes = v;
        }
        if let Some(v) = env.get::<usize>("PDF_PARSER_MAX_SCAN_BYTES") {
            section.max_scan_bytes = v;
        }
        if let Some(v) = env.get::<usize>("PDF_PARSER_MAX_INLINE_BYTES") {
            section.max_inline_bytes = v;
        }
        if let Some(v) = env.get::<usize>("PDF_PARSER_MAX_FORMS") {
            section.max_forms = v;
        }
        if let Some(v) = env.get::<usize>("PDF_PARSER_MAX_PAGES") {
            section.max_pages = v;
        }
        if let Some(v) = env.get::<usize>("PDF_PARSER_MAX_NESTING_DEPTH") {
            section.max_nesting_depth = v;
        }
        if let Some(v) = env.get::<bool>("PDF_PARSER_DATA_TM_FONT_INFO") {
            section.data_tm_font_info = v;
        }
        if let Some(v) = env.get::<bool>("PDF_PARSER_IGNORE_ENCRYPTION") {
            section.ignore_encryption = v;
        }
        if let Some(v) = env.get::<bool>("PDF_PARSER_IGNORE_FILTER_DECODING_ERRORS") {
            section.ignore_filter_decoding_errors = v;
        }
        if let Some(v) = env.get::<bool>("PDF_PARSER_IGNORE_MISSING_FILTER_DECODERS") {
            section.ignore_missing_filter_decoders = v;
        }
        config.set(section);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app: Container| async move {
            let section = app.config().get::<PdfParserConfig>().cloned().unwrap_or_default();
            Ok(Parser::with_config(section.to_core_config()))
        });
    }
}
