# Cookbook

Task-oriented recipes for extracting text, reading invoice coordinates, inspecting `/Info` and XMP metadata, and handling untrusted PDF uploads safely.

## Recipe 1: Extract text from the first N pages for search indexing

**Goal:** Index the opening pages of large uploaded PDFs without retaining embedded image bytes in memory.

```rust
use laravel_rust_pdf_parser::{Config, Parser, PdfError};

pub fn extract_search_preview(pdf_bytes: &[u8], max_pages: usize) -> Result<String, PdfError> {
    let config = Config::new()
        .with_retain_image_content(false)
        .with_decode_memory_limit(8 * 1024 * 1024)
        .with_max_total_decoded_bytes(32 * 1024 * 1024);

    let parser = Parser::with_config(config);
    let document = parser.parse_content(pdf_bytes)?;
    document.get_text(Some(max_pages))
}
```

**How it works and pitfalls:** `with_retain_image_content(false)` skips allocating `/Subtype /Image` streams during parsing. `get_text(Some(max_pages))` skips empty pages and joins non-empty trimmed pages with `"\n\n"`. Passing `Some(0)` or `None` extracts every page.

## Recipe 2: Read positioned fields by X/Y coordinates

**Goal:** Extract text located in a known header row or column on a structured form or invoice, including active font metadata.

```rust
use laravel_rust_pdf_parser::{Config, Parser, PdfError, TextMatrixEntry};

pub fn extract_header_row(
    pdf_bytes: &[u8],
    target_y: f64,
    tolerance: f64,
) -> Result<Vec<TextMatrixEntry>, PdfError> {
    let config = Config::new().with_data_tm_font_info(true);
    let parser = Parser::with_config(config);
    let document = parser.parse_content(pdf_bytes)?;
    let pages = document.get_pages()?;
    let Some(first_page) = pages.first() else {
        return Ok(Vec::new());
    };
    Ok(first_page.get_text_xy(None, Some(target_y), 0.0, tolerance))
}
```

**How it works and pitfalls:** PDF coordinates place `(0, 0)` at the bottom-left of the page. Setting `x = None` returns every text fragment across that horizontal band. When both `x` and `y` are `None`, `get_text_xy` returns an empty vector.

## Recipe 3: Combine `/Info` dictionary fields and XMP metadata

**Goal:** Read title, author, creation date, page count, and structured XMP properties (such as `dc:subject` tags) from one unified map.

```rust
use laravel_rust_pdf_parser::{MetadataValue, Parser, PdfError};

#[derive(Debug, PartialEq, Eq)]
pub struct DocumentSummary {
    pub title: Option<String>,
    pub author: Option<String>,
    pub pages: i64,
    pub subjects: Vec<String>,
}

pub fn read_document_summary(pdf_bytes: &[u8]) -> Result<DocumentSummary, PdfError> {
    let document = Parser::new().parse_content(pdf_bytes)?;
    let details = document.get_details();

    let title = details
        .get("dc:title")
        .or_else(|| details.get("Title"))
        .and_then(MetadataValue::as_str)
        .map(str::to_owned);
    let author = details
        .get("Author")
        .or_else(|| details.get("dc:creator"))
        .and_then(MetadataValue::as_str)
        .map(str::to_owned);
    let pages = details
        .get("Pages")
        .and_then(MetadataValue::as_i64)
        .unwrap_or(0);
    let subjects = details
        .get("dc:subject")
        .and_then(MetadataValue::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(MetadataValue::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();

    Ok(DocumentSummary {
        title,
        author,
        pages,
        subjects,
    })
}
```

**How it works and pitfalls:** Info dictionary keys stay PascalCase (`Title`, `Author`, `CreationDate`), while XMP keys are lowercased with their XML prefix (`dc:title`, `dc:subject`, `pdf:producer`). Non-PDF XMP packets (where `dc:format` is set to something other than `"application/pdf"`) are ignored automatically.

## Recipe 4: Reject encrypted, corrupt, or oversized uploads cleanly

**Goal:** Map typed `PdfError` variants to explicit user-facing messages in an upload pipeline.

```rust
use laravel_rust_pdf_parser::{Config, LimitKind, Parser, PdfError};

pub fn validate_and_extract(pdf_bytes: &[u8]) -> Result<String, &'static str> {
    let config = Config::new()
        .with_retain_image_content(false)
        .with_ignore_filter_decoding_errors(false)
        .with_max_input_bytes(10 * 1024 * 1024)
        .with_decode_memory_limit(4 * 1024 * 1024);

    let parser = Parser::with_config(config);
    match parser.parse_content(pdf_bytes).and_then(|d| d.get_text(None)) {
        Ok(text) => Ok(text),
        Err(PdfError::EmptyPdf | PdfError::MissingPdfHeader) => Err("File is not a valid PDF."),
        Err(PdfError::EncryptedPdf) => Err("Password-protected PDFs are not supported."),
        Err(PdfError::LimitExceeded {
            kind: LimitKind::InputBytes | LimitKind::DecodeMemory | LimitKind::TotalDecodedBytes,
            ..
        }) => Err("PDF exceeds configured size limits."),
        Err(_) => Err("Unable to read PDF contents."),
    }
}
```

**How it works and pitfalls:** Always include a catch-all `_` arm when matching `PdfError` and `LimitKind`, because both enums are `#[non_exhaustive]`.

## Recipe 5: Resolve the configured `Parser` inside a Laravel application

**Goal:** Bind `PdfParserServiceProvider` once at startup and resolve the shared immutable `Parser` singleton across handlers.

```rust
use laravel::Application;
use laravel_rust_pdf_parser::{Parser, PdfParserConfig, PdfParserServiceProvider};

pub async fn parse_with_laravel_container(pdf_bytes: &[u8]) -> Result<String, laravel_rust_pdf_parser::PdfError> {
    let app = Application::configure()
        .with_providers(|providers| {
            providers.add(PdfParserServiceProvider);
        })
        .with_config(|config, _| {
            let section = config.section_mut::<PdfParserConfig>();
            section.retain_image_content = false;
            section.font_space_limit = -60;
        })
        .create();

    let parser = app.resolve::<Parser>().await;
    let document = parser.parse_content(pdf_bytes)?;
    document.get_text(None)
}
```

**How it works and pitfalls:** `Parser` and `Document` are `Send + Sync` with no global mutable state, so concurrent requests can share one `Parser` singleton without locking.
