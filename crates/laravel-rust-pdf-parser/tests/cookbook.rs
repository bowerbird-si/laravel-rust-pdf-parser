//! Compiled and executed recipes matching `docs/cookbook.md`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use laravel::Application;
use laravel_rust_pdf_parser::{
    Config, LimitKind, MetadataValue, Parser, PdfError, PdfParserConfig, PdfParserServiceProvider,
    TextMatrixEntry,
};

fn read_fixture_pdf(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../conformance/fixtures/pdfs")
        .join(name);
    std::fs::read(path).unwrap()
}

// Recipe 1: Extract text from the first N pages for search indexing.
fn extract_search_preview(pdf_bytes: &[u8], max_pages: usize) -> Result<String, PdfError> {
    let config = Config::new()
        .with_retain_image_content(false)
        .with_decode_memory_limit(8 * 1024 * 1024)
        .with_max_total_decoded_bytes(32 * 1024 * 1024);

    let parser = Parser::with_config(config);
    let document = parser.parse_content(pdf_bytes)?;
    document.get_text(Some(max_pages))
}

#[test]
fn recipe_1_search_preview() {
    let pdf = read_fixture_pdf("multipage.pdf");
    assert_eq!(extract_search_preview(&pdf, 1).unwrap(), "Page One Text");
    assert_eq!(
        extract_search_preview(&pdf, 3).unwrap(),
        "Page One Text\n\nPage Three Text"
    );
}

// Recipe 2: Read positioned fields by X/Y coordinates.
fn extract_header_row(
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

#[test]
fn recipe_2_header_row_coordinates() {
    let pdf = read_fixture_pdf("text_layout_positioning.pdf");
    let row = extract_header_row(&pdf, 720.0, 1.0).unwrap();
    let texts: Vec<&str> = row.iter().map(|e| e.text.as_str()).collect();
    assert_eq!(texts, vec!["Alpha", "Beta"]);
    assert_eq!(row[0].font_id.as_deref(), Some("F1"));
}

// Recipe 3: Combine /Info dictionary fields and XMP metadata.
#[derive(Debug, PartialEq, Eq)]
struct DocumentSummary {
    title: Option<String>,
    author: Option<String>,
    pages: i64,
    subjects: Vec<String>,
}

fn read_document_summary(pdf_bytes: &[u8]) -> Result<DocumentSummary, PdfError> {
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
    let pages = details.get("Pages").and_then(MetadataValue::as_i64).unwrap_or(0);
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

#[test]
fn recipe_3_info_and_xmp_summary() {
    let pdf = read_fixture_pdf("metadata_info_and_xmp.pdf");
    let summary = read_document_summary(&pdf).unwrap();
    assert_eq!(summary.title.as_deref(), Some("XMP Title Value"));
    assert_eq!(summary.author.as_deref(), Some("Jane"));
    assert_eq!(summary.pages, 1);
    assert_eq!(summary.subjects, vec!["alpha", "beta", "gamma"]);
}

// Recipe 4: Reject encrypted, corrupt, or oversized uploads cleanly.
fn validate_and_extract(pdf_bytes: &[u8]) -> Result<String, &'static str> {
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

#[test]
fn recipe_4_upload_validation() {
    assert_eq!(validate_and_extract(b"").unwrap_err(), "File is not a valid PDF.");
    let encrypted = read_fixture_pdf("encrypted_flag.pdf");
    assert_eq!(
        validate_and_extract(&encrypted).unwrap_err(),
        "Password-protected PDFs are not supported."
    );
    let valid = read_fixture_pdf("simple_hello.pdf");
    assert_eq!(validate_and_extract(&valid).unwrap(), "Hello, PDF world!");
}

// Recipe 5: Resolve the configured Parser inside a Laravel application.
async fn parse_with_laravel_container(pdf_bytes: &[u8]) -> Result<String, PdfError> {
    let app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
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

#[tokio::test]
async fn recipe_5_laravel_container() {
    let pdf = read_fixture_pdf("simple_hello.pdf");
    assert_eq!(
        parse_with_laravel_container(&pdf).await.unwrap(),
        "Hello, PDF world!"
    );
}
