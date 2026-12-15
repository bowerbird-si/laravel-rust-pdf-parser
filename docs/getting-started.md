# Getting started

Install `laravel-rust-pdf-parser`, parse a PDF from bytes or disk, and bind `Parser` in a Laravel for Rust application container.

## Prerequisites

- Rust 1.99 or newer (edition 2024).
- `laravel-rust` 0.3 if you use the Laravel adapter crate. For framework-free projects, depend directly on `laravel-rust-pdf-parser-core`.

## Installation

Add the crate to `Cargo.toml`:

```toml
[dependencies]
laravel-rust-pdf-parser = { git = "https://github.com/bowerbird-si/laravel-rust-pdf-parser" }
```

To use the framework-free parser without `laravel-rust`, add `laravel-rust-pdf-parser-core` instead:

```toml
[dependencies]
laravel-rust-pdf-parser-core = { git = "https://github.com/bowerbird-si/laravel-rust-pdf-parser" }
```

## Parse a PDF in memory

`Parser::parse_content` reads raw PDF bytes and returns a `Document`. Call `get_text(None)` to extract plain text across all pages and `get_details()` to read `/Info` and XMP metadata:

```rust
use laravel_rust_pdf_parser::{Config, MetadataValue, Parser};

fn extract_summary(pdf_bytes: &[u8]) -> Result<(String, Option<String>), laravel_rust_pdf_parser::PdfError> {
    let parser = Parser::with_config(Config::new().with_retain_image_content(false));
    let document = parser.parse_content(pdf_bytes)?;

    let text = document.get_text(None)?;
    let title = document
        .get_details()
        .get("Title")
        .and_then(MetadataValue::as_str)
        .map(str::to_owned);
    Ok((text, title))
}
```

## Register the Laravel service provider

Add `PdfParserServiceProvider` during application bootstrap to load `PDF_PARSER_*` environment settings into `PdfParserConfig` and bind a singleton `Parser`:

```rust
use laravel::Application;
use laravel_rust_pdf_parser::{Parser, PdfParserConfig, PdfParserServiceProvider};

async fn bootstrap_example() {
    let app = Application::configure()
        .with_providers(|providers| {
            providers.add(PdfParserServiceProvider);
        })
        .with_config(|config, _| {
            let section = config.section_mut::<PdfParserConfig>();
            section.retain_image_content = false;
            section.decode_memory_limit = 16 * 1024 * 1024;
        })
        .create();

    let _parser = app.resolve::<Parser>().await;
}
```

## Next

- Review all limits and defaults in [Configuration](configuration.md).
- Copy complete workflows from the [Cookbook](cookbook.md).
- Check PHP-to-Rust equivalents in [Migrating from PHP](migrating-from-php.md).
