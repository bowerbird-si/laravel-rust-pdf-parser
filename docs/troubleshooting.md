# Troubleshooting

Common failure modes, their exact `PdfError` variants, why they happen, and how to fix or configure around them.

## `PdfError::EncryptedPdf` on an unencrypted PDF

**Cause:** Some generators write a placeholder `/Encrypt` entry in the trailer dictionary even when the content streams are not encrypted.

**Fix:** If the PDF is genuinely unencrypted, enable `.with_ignore_encryption(true)` on `Config` (or `PDF_PARSER_IGNORE_ENCRYPTION=true`). Genuinely encrypted PDFs are out of scope and cannot be decrypted by this package.

## `PdfError::LimitExceeded` during parsing

**Cause:** A stream or structural feature exceeded one of the default security caps (for example `LimitKind::DecodeMemory` at 64 MiB per stream, `LimitKind::TotalDecodedBytes` at 256 MiB per document, or `LimitKind::InputBytes` at 256 MiB).

**Fix:** Match `PdfError::LimitExceeded { kind, limit }` to identify which cap fired. For large trusted local files, raise the specific limit on `Config` (for example `.with_decode_memory_limit(128 * 1024 * 1024)`). Keep tight caps on untrusted uploads.

## `PdfError::UnsupportedFilter` on image streams

**Cause:** `with_ignore_missing_filter_decoders(false)` was set on a PDF containing `DCTDecode`, `JPXDecode`, `CCITTFaxDecode`, `JBIG2Decode`, or `Crypt` streams.

**Fix:** Keep the default `with_ignore_missing_filter_decoders(true)` so unsupported image filters are skipped cleanly while text content streams still decode. If you only need text, also set `with_retain_image_content(false)`.

## `Page::get_text()` returns empty text for a scanned PDF

**Cause:** Scanned PDFs store page content as raster image XObjects (`/Subtype /Image`) with no text-showing operators (`Tj`, `TJ`).

**Fix:** This package extracts embedded PDF text and does not perform OCR. Inspect `page.get_xobjects()` to check whether the page contains only `ObjectKind::ImageXObject` entries.

## Words run together or split unexpectedly in `TJ` text

**Cause:** Some PDF generators emit tighter or wider numeric kerning offsets inside `TJ` arrays than the default `-50` threshold.

**Fix:** Adjust `Config::with_font_space_limit(limit)`. A less negative value (such as `-20`) inserts spaces on smaller gaps; a more negative value (such as `-100`) joins words across wider kerning offsets.

## `PdfError::MissingCatalog`

**Cause:** The PDF parsed its indirect objects, but contained no `/Type /Catalog`, `/Type /Pages`, or `/Type /Page` objects.

**Fix:** Inspect `document.get_objects()` to confirm whether the file is a fragment or a corrupt document.
