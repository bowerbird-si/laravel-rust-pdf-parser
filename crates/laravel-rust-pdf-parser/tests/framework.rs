//! Exercise `PdfParserServiceProvider` in a real Laravel for Rust application container.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use laravel::Application;
use laravel_rust_pdf_parser::{Parser, PdfParserConfig, PdfParserServiceProvider};

#[tokio::test]
async fn provider_resolves_configured_parser_and_extracts_text() {
    let app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(PdfParserServiceProvider);
        })
        .with_config(|config, _| {
            let section = config.section_mut::<PdfParserConfig>();
            section.retain_image_content = false;
            section.font_space_limit = -60;
            section.decode_memory_limit = 8 * 1024 * 1024;
        })
        .create();

    let parser = app.resolve::<Parser>().await;
    assert!(!parser.config().retain_image_content());
    assert_eq!(parser.config().font_space_limit(), -60);
    assert_eq!(parser.config().decode_memory_limit(), 8 * 1024 * 1024);

    let pdf_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../conformance/fixtures/pdfs/simple_hello.pdf");
    let doc = parser.parse_file(pdf_path).unwrap();
    assert_eq!(doc.get_text(None).unwrap(), "Hello, PDF world!");
    assert_eq!(
        doc.get_details().get("Author").and_then(|v| v.as_str()),
        Some("Jane Van Placeholder")
    );
}
