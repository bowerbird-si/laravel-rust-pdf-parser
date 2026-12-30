//! Top-level PDF parser entry point.
//!
//! PHP equivalent: `Smalot\PdfParser\Parser`.

use std::path::Path;

use crate::config::Config;
use crate::document::Document;
use crate::error::PdfError;
use crate::object::PdfObject;
use crate::xref;

/// PDF parser configured with [`Config`].
///
/// PHP equivalent: `Smalot\PdfParser\Parser`.
///
/// ```
/// use laravel_rust_pdf_parser_core::{Config, Parser, PdfError};
///
/// let parser = Parser::with_config(Config::new().with_retain_image_content(false));
/// let err = parser.parse_content(b"").unwrap_err();
/// assert!(matches!(err, PdfError::EmptyPdf));
/// ```
#[derive(Clone, Debug, Default)]
pub struct Parser {
    config: Config,
}

impl Parser {
    /// Creates a parser with default safe [`Config`].
    ///
    /// PHP equivalent: `new Parser()`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            config: Config::default(),
        }
    }

    /// Creates a parser with the supplied [`Config`].
    ///
    /// PHP equivalent: `new Parser($cfg, $config)`.
    #[must_use]
    pub fn with_config(config: Config) -> Self {
        Self { config }
    }

    /// Returns a reference to the parser's active [`Config`].
    ///
    /// PHP equivalent: `Parser::getConfig()`.
    #[must_use]
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Parses raw PDF bytes into a [`Document`].
    ///
    /// PHP equivalent: `Parser::parseContent(string $content)`.
    pub fn parse_content(&self, content: &[u8]) -> Result<Document, PdfError> {
        self.config.validate()?;
        let parsed = xref::parse_pdf(content, &self.config)?;

        let mut doc = Document::with_config(self.config.clone());
        let mut work = parsed.work;
        doc.set_trailer(parsed.trailer);

        let objects = parsed
            .objects
            .into_iter()
            .map(|raw| {
                PdfObject::with_remaining_filters(raw.id, raw.header, raw.content, raw.remaining_filters)
            })
            .collect();
        doc.set_objects(objects);

        work.details(&doc)?;
        doc.work = std::sync::Arc::new(std::sync::Mutex::new(work));
        doc.init()?;
        doc.page_count = Some(match doc.get_pages() {
            Ok(pages) => pages.len(),
            Err(err @ PdfError::LimitExceeded { .. }) => return Err(err),
            Err(_) => 0,
        });

        Ok(doc)
    }

    /// Reads a PDF file from disk and parses it identically to [`Self::parse_content`].
    ///
    /// Applications handling untrusted paths must validate and sandbox `path` before calling this
    /// method, or load bytes themselves and call [`Self::parse_content`].
    ///
    /// PHP equivalent: `Parser::parseFile(string $filename)`.
    pub fn parse_file(&self, path: impl AsRef<Path>) -> Result<Document, PdfError> {
        use std::io::Read;
        self.config.validate()?;
        let file = std::fs::File::open(path)?;
        let limit = self.config.max_input_bytes();
        let end = if limit == 0 {
            u64::MAX
        } else {
            (limit as u64).saturating_add(1)
        };
        let mut bytes = Vec::new();
        file.take(end).read_to_end(&mut bytes)?;
        self.parse_content(&bytes)
    }
}
