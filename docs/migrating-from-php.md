# Migrating from PHP

Side-by-side equivalents between `smalot/pdfparser` v2.15.0 in PHP and `laravel-rust-pdf-parser` in Rust, including every deliberate difference.

## Before and after

PHP:

```php
$config = new \Smalot\PdfParser\Config();
$config->setRetainImageContent(false);
$config->setFontSpaceLimit(-60);

$parser = new \Smalot\PdfParser\Parser([], $config);
$pdf = $parser->parseFile('document.pdf');
$text = $pdf->getText();
$details = $pdf->getDetails();
```

Rust:

```rust
use laravel_rust_pdf_parser::{Config, Parser};

fn parse_document(path: &str) -> Result<(), laravel_rust_pdf_parser::PdfError> {
    let config = Config::new()
        .with_retain_image_content(false)
        .with_font_space_limit(-60);

    let parser = Parser::with_config(config);
    let doc = parser.parse_file(path)?;
    let _text = doc.get_text(None)?;
    let _details = doc.get_details();
    Ok(())
}
```

## API mapping

| PHP (`smalot/pdfparser` v2.15.0) | Rust (`laravel-rust-pdf-parser`) |
| --- | --- |
| `new Parser($cfg, $config)` | `Parser::with_config(Config::new()...)` |
| `Parser::parseContent($bytes)` | `Parser::parse_content(&[u8]) -> Result<Document, PdfError>` |
| `Parser::parseFile($path)` | `Parser::parse_file(path) -> Result<Document, PdfError>` |
| `Parser::getConfig()` | `Parser::config() -> &Config` |
| `Document::getText($pageLimit)` | `Document::get_text(Option<usize>) -> Result<String, PdfError>` |
| `Document::getPages()` | `Document::get_pages() -> Result<Vec<Page<'_>>, PdfError>` |
| `Document::getDetails()` | `Document::get_details() -> BTreeMap<String, MetadataValue>` |
| `Document::extractXMPMetadata($xml)` | `Document::extract_xmp_metadata(&[u8]) -> Result<(), PdfError>` |
| `Document::getObjects()` | `Document::get_objects() -> &[PdfObject]` |
| `Document::getObjectById($id)` | `Document::get_object_by_id(ObjectId)` / `get_object_by_id_str(&str)` |
| `Document::getObjectsByType($t, $st)` | `Document::get_objects_by_type(&str, Option<&str>)` |
| `Document::hasObjectsByType($t, $st)` | `Document::has_objects_by_type(&str, Option<&str>)` |
| `Document::getDictionary()` | `Document::get_dictionary() -> &BTreeMap<String, TypeIndex>` |
| `Document::getFonts()` / `getFirstFont()` | `Document::get_fonts()` / `Document::get_first_font()` |
| `Document::getTrailer()` | `Document::get_trailer() -> &Header` |
| `Document::setObjects()` / `setTrailer()` / `init()` | `Document::set_objects()` / `set_trailer()` / `init()` |
| `Page::getText()` | `Page::get_text() -> String` |
| `Page::getTextArray()` | `Page::get_text_array() -> Vec<String>` |
| `Page::getDetails($deep)` | `Page::get_details(bool)` |
| `Page::getFonts()` / `getFont($id)` | `Page::get_fonts()` / `Page::get_font(&str)` |
| `Page::getXObjects()` / `getXObject($id)` | `Page::get_xobjects()` / `Page::get_xobject(&str)` |
| `Page::getDataTm()` | `Page::get_data_tm() -> Vec<TextMatrixEntry>` |
| `Page::getTextXY($x, $y, $xe, $ye)` | `Page::get_text_xy(Option<f64>, Option<f64>, f64, f64)` |
| `Page::getPageNumber()` | `Page::page_number() -> usize` |
| `Page::extractRawData()` / `getDataCommands()` | `Page::extract_raw_data()` / `Page::get_data_commands()` |
| `Page::isFpdf()` | `Page::is_fpdf()` / `Document::is_fpdf()` |
| `Font::getName()` / `getType()` / `getDetails()` | `Font::name()` / `Font::font_type()` / `Font::details(bool)` |
| `Font::decodeText()` / `decodeContent()` | `Font::decode_text()` / `Font::decode_content()` |
| `Font::translateChar()` / `setTable()` | `Font::translate_char()` / `Font::set_table()` |
| `Font::calculateTextWidth($text, $missing)` | `Font::calculate_text_width(&str) -> (Option<f64>, Vec<String>)` |
| `Font::decodeOctal` / `decodeHexadecimal` / `decodeEntities` / `decodeUnicode` / `uchr` | `decode_octal` / `decode_hexadecimal` / `decode_entities` / `decode_unicode` / `uchr` |
| `Encoding::translateChar($code)` / `getDetails()` | `Encoding::translate_char(u8)` / `Encoding::details()` |
| `PDFDocEncoding::convertPDFDoc2UTF8($bytes)` | `convert_pdf_doc_to_utf8(&[u8])` |
| `FilterHelper::getAvailableFilters()` / `decodeFilter()` | `FilterHelper::available_filters()` / `FilterHelper::decode_filter()` |
| `Header::parse()` / `has()` / `get()` / `getDetails()` | `Header::parse()` / `has()` / `get()` / `details()` |

## Deliberate differences from PHP

- **Bounded default `decode_memory_limit` (`config.decode_memory_limit`):** PHP defaults to `0` (unlimited). Rust defaults to 64 MiB per stream (plus a 256 MiB cumulative per-document cap `max_total_decoded_bytes`) to stop decompression bombs by default. Pass `.with_decode_memory_limit(0)` explicitly if you need unlimited single-stream decoding on trusted local files.
- **Odd-digit `ASCIIHexDecode` padding before `>` (`filter.ascii_hex`):** Follows ISO 32000-1 §7.4.2 by padding an odd trailing hex digit before `>` with a trailing `0` nibble (`414>` decodes to `[0x41, 0x40]`). PHP v2.15.0 left-pads the final nibble (`[0x41, 0x04]`).
- **`ASCII85Decode` `z` zero-tuple shortcut (`filter.ascii85`):** Follows ISO 32000-1 §7.4.3 by expanding standalone `z` at group position 0 to four zero bytes (`\x00\x00\x00\x00`). PHP v2.15.0 rejects `z~>` with an invalid-code error.
- **Escaped backslash `\\` in literal strings (`object.element.strings`):** Follows ISO 32000-1 §7.3.4.2 Table 3 by decoding `\\` inside `(...)` literal strings to a single backslash `\`. PHP v2.15.0 drops `\\` in `ElementString` and content-stream literal strings.
- **PNG predictors in XRef streams (`xref.stream.png_predictor`):** Implements PNG Sub (11), Up (12), Average (13), and Paeth (14) strictly per RFC 2083 §6 / ISO 32000-1 §7.4.4.4 using reconstructed left/up/up-left bytes.
- **Typed `TextMatrixEntry` and `MetadataValue`:** `Page::get_data_tm()` returns strongly typed `[f64; 6]` matrices instead of PHP's mixed string/number arrays.
- **FPDF/FPDI mutating object constructors (`page.fpdf_compat`):** Exposes `Document::is_fpdf()` and `Page::is_fpdf()` to detect FPDF-generated PDFs; PHP's mutating `createPageForFpdf` / `createPDFObjectForFpdf` class-cloning helpers are omitted in favour of immutable `Document` inspection.
- **Typed errors (`PdfError`):** All failures return a `#[non_exhaustive]` `PdfError` enum rather than untyped PHP `\Exception` strings.
