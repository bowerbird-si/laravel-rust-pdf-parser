# Changelog

All notable changes to this package. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow the package standards'
versioning rules: while the version is `0.x`, a minor release may break, a patch never does.

## [Unreleased]

## [0.1.0] - 2026-12-30

### Added

- Configurable document limits default to 700,000 values, 150,000 objects, 14,000,000 content tokens per extraction, 20,000 fonts and 100,000 XMP nodes.

- Independent pure-Rust core crate `laravel-rust-pdf-parser-core` implementing PDF parsing, classic and PDF 1.5 cross-reference streams (with PNG predictors and compressed `/ObjStm` object streams), five bounded stream filters (`FlateDecode`, `LZWDecode`, `ASCIIHexDecode`, `ASCII85Decode`, `RunLengthDecode`), font/encoding/`ToUnicode` CMap decoding, `/Info` and XMP metadata extraction, content-stream layout extraction (`get_text`, `get_text_array`, `get_data_tm`, `get_text_xy`), marked content (`/ActualText`, `/ReversedChars`), Form XObjects, and inline image skipping.
- Laravel for Rust 0.7 adapter crate `laravel-rust-pdf-parser` with `PdfParserServiceProvider` and `PdfParserConfig`.
- Committed `cargo-fuzz` targets (`fuzz_parse_content`, `fuzz_filters`, `fuzz_cmap_and_xmp`) with synthetic seed corpora and adversarial security tests.
- Full conformance test suite against all 146 recorded PHP fixtures and complete user documentation in `docs/`.
