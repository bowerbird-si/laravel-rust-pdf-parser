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
| `Page::getText()` | `Page::get_text() -> Result<String, PdfError>` |
| `Page::getTextArray()` | `Page::get_text_array() -> Result<Vec<String>, PdfError>` |
| `Page::getDetails($deep)` | `Page::get_details(bool)` |
| `Page::getFonts()` / `getFont($id)` | `Page::get_fonts()` / `Page::get_font(&str)` |
| `Page::getXObjects()` / `getXObject($id)` | `Page::get_xobjects()` / `Page::get_xobject(&str)` |
| `Page::getDataTm()` | `Page::get_data_tm() -> Result<Vec<TextMatrixEntry>, PdfError>` |
| `Page::getTextXY($x, $y, $xe, $ye)` | `Page::get_text_xy(Option<f64>, Option<f64>, f64, f64)` |
| `Page::getPageNumber()` | `Page::page_number() -> usize` |
| `Page::extractRawData()` / `getDataCommands()` | `Page::extract_raw_data()` / `Page::get_data_commands()` |
| `Page::isFpdf()` / `createPageForFpdf()` | `Page::is_fpdf()` / `Page::fpdf_xobject_page(&str)` |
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

- **Bounded default `decode_memory_limit` (`config.decode_memory_limit`):** Parser configuration requires positive limits. The defaults allow 32 MiB per stream and 128 MiB of decoded data per document. PHP defaults to unlimited decoding.
- **Odd-digit `ASCIIHexDecode` padding before `>` (`filter.ascii_hex`):** Follows ISO 32000-1 §7.4.2 by padding an odd trailing hex digit before `>` with a trailing `0` nibble (`414>` decodes to `[0x41, 0x40]`). PHP v2.15.0 left-pads the final nibble (`[0x41, 0x04]`).
- **`ASCII85Decode` `z` zero-tuple shortcut (`filter.ascii85`):** Follows ISO 32000-1 §7.4.3 by expanding standalone `z` at group position 0 to four zero bytes (`\x00\x00\x00\x00`). PHP v2.15.0 rejects `z~>` with an invalid-code error.
- **Escaped backslash `\\` in literal strings (`object.element.strings`):** Follows ISO 32000-1 §7.3.4.2 Table 3 by decoding `\\` inside `(...)` literal strings to a single backslash `\`. PHP v2.15.0 drops `\\` in `ElementString` and content-stream literal strings.
- **PNG predictors in XRef streams (`xref.stream.png_predictor`):** Implements PNG Sub (11), Up (12), Average (13), and Paeth (14) strictly per RFC 2083 §6 / ISO 32000-1 §7.4.4.4 using reconstructed left/up/up-left bytes.
- **Typed `TextMatrixEntry` and `MetadataValue`:** `Page::get_data_tm()` returns strongly typed `[f64; 6]` matrices instead of PHP's mixed string/number arrays.
- **Typed errors (`PdfError`):** All failures return a `#[non_exhaustive]` `PdfError` enum rather than untyped PHP `\Exception` strings.
- **Page text (`page.get_text`)**
   The parser preserves mapped ligatures and characters outside the basic multilingual plane where PHP can return control bytes or `??`. It ignores PDF comments and stray operators inside text arrays. Inferred spaces, tabs and line breaks can differ, especially when the selected fonts differ. Form text keeps its trailing space. Line moves reset horizontal positioning. The double-quote operator emits only the decoded string, while PHP can include the numeric operands. A text block keeps relative moves across `Tm` commands until the next `BT`. An indirect encoding dictionary with a base encoding and differences can map the space glyph to a no-break space.

## Stream recovery

A Flate stream ending at a sync flush can yield readable text without a final block. When the declared dimensions of a filtered image exceed the stream budget, check the remaining filters before using the encoded bytes.

## Incremental updates

For incremental PDFs, the trailer’s `/Root` selects the catalog. A newer revision can replace or free an object. This can produce different pages from PHP when multiple catalogs remain in the file.
