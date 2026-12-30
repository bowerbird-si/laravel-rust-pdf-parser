# Configuration

Configure text spacing heuristics, image retention, stream filter error handling, and resource caps through `Config` or `PdfParserConfig`.

## Why limits are enabled by default

PDF files often arrive from external uploads and third-party generators. Unbounded decompression or deeply nested structures can exhaust heap memory or CPU. Choose positive limits for your workload and handle `PdfError::LimitExceeded`.

## Core `Config` options

Build a `Config` with chained `with_*` methods and pass it to `Parser::with_config`.

| Method | Env key (Laravel adapter) | Default | Effect |
| --- | --- | --- | --- |
| `with_font_space_limit(i32)` | `PDF_PARSER_FONT_SPACE_LIMIT` | `-50` | Threshold in thousandths of a text-space unit for inserting a word space in `TJ` kerning arrays. |
| `with_horizontal_offset(String)` | `PDF_PARSER_HORIZONTAL_OFFSET` | `" "` | Horizontal offset separator string stored in configuration. |
| `with_retain_image_content(bool)` | `PDF_PARSER_RETAIN_IMAGE_CONTENT` | `true` | When `false`, skips decoding and storing `/Type /XObject /Subtype /Image` stream bytes. |
| `with_decode_memory_limit(usize)` | `PDF_PARSER_DECODE_MEMORY_LIMIT` | `33_554_432` (32 MiB) | Maximum decompressed bytes per stream. |
| `with_max_total_decoded_bytes(usize)` | `PDF_PARSER_MAX_TOTAL_DECODED_BYTES` | `134_217_728` (128 MiB) | Cumulative decoded bytes, including names resolved from indirect entries in filter arrays. |
| `with_max_values(usize)` | `PDF_PARSER_MAX_VALUES` | `700_000` | Maximum parsed object values. |
| `with_max_page_tokens(usize)` | `PDF_PARSER_MAX_PAGE_TOKENS` | `1_000_000` | Maximum content tokens per page. |
| `with_max_total_tokens(usize)` | `PDF_PARSER_MAX_TOTAL_TOKENS` | `14_000_000` | Maximum content tokens per document text call. |
| `with_max_content_references(usize)` | `PDF_PARSER_MAX_CONTENT_REFERENCES` | `1_000_000` | Maximum page content references. |
| `with_max_text_decode_bytes(usize)` | `PDF_PARSER_MAX_TEXT_DECODE_BYTES` | `134_217_728` | Input and output of text decoding per call. |
| `with_max_fonts(usize)` | `PDF_PARSER_MAX_FONTS` | `20_000` | Maximum inline and indirect fonts per document (default 20_000). |
| `with_max_total_xmp_nodes(usize)` | `PDF_PARSER_MAX_TOTAL_XMP_NODES` | `100_000` | Maximum XMP nodes across all packets per document (default 100_000). |
| `with_max_scan_bytes(usize)` | `PDF_PARSER_MAX_SCAN_BYTES` | `268_435_456` | Maximum content bytes scanned. |
| `with_max_inline_bytes(usize)` | `PDF_PARSER_MAX_INLINE_BYTES` | `33_554_432` | Maximum inline image header and unsuccessful search bytes. |
| `with_max_forms(usize)` | `PDF_PARSER_MAX_FORMS` | `100_000` | Maximum form visits. |
| `with_max_pages(usize)` | `PDF_PARSER_MAX_PAGES` | `100_000` | Maximum page count, including repeated page references. |
| `with_max_input_bytes(usize)` | `PDF_PARSER_MAX_INPUT_BYTES` | `134_217_728` (128 MiB) | Maximum raw PDF input slice size. |
| `with_max_nesting_depth(usize)` | `PDF_PARSER_MAX_NESTING_DEPTH` | `5000` | Maximum nesting depth for arrays `[...]` and dictionaries `<< ... >>`; deeper containers are skipped cleanly. |
| `with_data_tm_font_info(bool)` | `PDF_PARSER_DATA_TM_FONT_INFO` | `false` | Appends active font resource ID and font size to `Page::get_data_tm()` entries. |
| `with_ignore_encryption(bool)` | `PDF_PARSER_IGNORE_ENCRYPTION` | `false` | Allows reading unencrypted documents that carry a spurious `/Encrypt` trailer entry. |
| `with_ignore_filter_decoding_errors(bool)` | `PDF_PARSER_IGNORE_FILTER_DECODING_ERRORS` | `true` | When `false`, aborts parsing on corrupt filter streams instead of keeping raw bytes. |
| `with_ignore_missing_filter_decoders(bool)` | `PDF_PARSER_IGNORE_MISSING_FILTER_DECODERS` | `true` | When `false`, fails on unimplemented image/crypt filters (`DCTDecode`, `JPXDecode`, etc.). |

## Structural security caps

The parser checks these structural limits during traversal.

| Method | Default | Guarded structure |
| --- | --- | --- |
| `with_max_xref_entries(usize)` | `1_000_000` | Total cross-reference entries per document |
| `with_max_objects(usize)` | `150_000` | Total indirect objects including `/ObjStm` expansions |
| `with_max_xref_sections(usize)` | `1024` | `/Prev` incremental cross-reference hops |
| `with_max_indirection_depth(usize)` | `64` | Chained indirect object reference lookups |
| `with_max_page_tree_depth(usize)` | `1024` | Nested `/Pages` tree depth |
| `with_max_bfrange_span(usize)` | `65_536` | Single `beginbfrange` range span in `ToUnicode` CMaps |
| `with_max_cmap_entries(usize)` | `524_288` | Total CMap entries and widths per document |
| `with_max_xmp_bytes(usize)` | `4_194_304` (4 MiB) | Maximum XMP metadata XML packet size |
| `with_max_xmp_depth(usize)` | `128` | Maximum XMP XML element nesting depth |
| `with_max_xmp_nodes(usize)` | `10_000` | Maximum XMP XML element count per packet |

## Choosing a profile for uploaded PDFs

For untrusted user uploads in a web service, drop image payloads and tighten the per-stream and total decode caps:

```rust
use laravel_rust_pdf_parser::{Config, Parser};

let config = Config::new()
    .with_retain_image_content(false)
    .with_max_input_bytes(20 * 1024 * 1024)
    .with_decode_memory_limit(8 * 1024 * 1024)
    .with_max_total_decoded_bytes(32 * 1024 * 1024);

let _parser = Parser::with_config(config);
```
