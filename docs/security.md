# Security

Run untrusted PDFs in a separate worker with a memory limit and a deadline. Parser limits count specific operations and bytes. They do not guarantee a maximum process size or runtime.

Trust boundaries, default resource limits enforced by the parser, and application responsibilities when processing untrusted PDF files.

## Trust boundaries

- **Untrusted input:** Raw PDF bytes passed to `Parser::parse_content` or read from disk by `Parser::parse_file`, including cross-reference tables, cross-reference streams, compressed object streams (`/ObjStm`), stream filters, `ToUnicode` CMaps, and embedded XMP XML packets.
- **Trusted boundary:** Configuration limits provided by the calling application via `Config` or `PdfParserConfig`.

## What the package enforces

- **Incremental decompression caps:** `FlateDecode`, `LZWDecode`, `RunLengthDecode`, `ASCIIHexDecode`, and `ASCII85Decode` count decoded bytes incrementally and abort before exceeding `decode_memory_limit` (default 32 MiB) or `max_total_decoded_bytes` (default 128 MiB). Raw DEFLATE fallback runs strictly in memory with no temporary files.
- **Iterative parsing and drop:** Nested PDF arrays `[...]` and dictionaries `<< ... >>` use heap-backed iterative parsing, iterative `Drop`, and iterative `Clone`, with comment scanning in a flat loop, so deep nesting up to `max_nesting_depth` (5000) does not overflow the thread stack.
- **Cycle and DAG guards:** Visited sets stop cyclic `/Prev` xref chains (capped by `max_xref_sections`), cyclic indirect object references (`max_indirection_depth`), cyclic `/Pages` trees (`max_page_tree_depth`), and cyclic or diamond-DAG Form XObject `Do` chains (each Form XObject contributes text at most once per page).
- **Bounded CMap and XMP parsing:** `ToUnicode` CMap `beginbfrange` spans are capped at `max_bfrange_span` (65,536) and total entries at `max_cmap_entries` (524,288). XMP XML parsing rejects `<!DOCTYPE` / `<!ENTITY` declarations (blocking XXE and billion-laughs expansion) and caps bytes (`max_xmp_bytes`), depth (`max_xmp_depth`), and nodes (`max_xmp_nodes`).
- **Memory safety:** Both library crates set `#![forbid(unsafe_code)]` and deny `clippy::unwrap_used` and `clippy::expect_used`. All traversal state is local to each call with zero global mutable state.

## What your application must still do

- **Validate file paths before `parse_file`:** Do not pass unsanitized user-controlled paths to `Parser::parse_file`. Load uploaded bytes through your storage layer and pass them to `Parser::parse_content`.
- **Tighten limits for multi-tenant uploads:** Lower `max_input_bytes`, `decode_memory_limit`, and `max_total_decoded_bytes` to match your worker memory budget, and set `retain_image_content = false` when only text or metadata is needed.
- **Enforce request timeouts and concurrency caps:** Apply standard web-worker request timeouts and upload size limits at the HTTP layer.

## Fuzzing and vulnerability reporting

Committed `cargo-fuzz` targets (`fuzz_parse_content`, `fuzz_filters`, `fuzz_cmap_and_xmp`) and synthetic seed corpora live under `fuzz/`. See the [threat model](../design/threat-model.md) for the full threat matrix and [SECURITY.md](../SECURITY.md) for private vulnerability reporting.

## Setting a worker budget

Stream byte limits return an error even when ordinary decoding errors are tolerated. The parser checks the page count when it opens the document. The parser decodes a shared stream once. Joining repeated stream references on a single page also counts against a per-page byte allowance equal to the document decode cap.

Each ToUnicode mapping counts toward the CMap entry limit, including replacements. A destination can contain up to 256 UTF-8 bytes. Form extraction follows the configured indirect reference depth up to 64 nested forms.

For uploads, run parsing and extraction in a worker process with a memory limit and a deadline. Terminate the worker if its deadline expires. The parser limits work by counting bytes, objects and references. It does not enforce a wall-clock deadline or interrupt a blocked file read.

## Work limits

Parser configuration requires positive limits. The defaults allow 32 MiB per stream and 128 MiB of decoded data per document. PHP defaults to unlimited decoding. The defaults allow 700,000 object values (`with_max_values`), 1,000,000 content tokens per page (`with_max_page_tokens`) and 14,000,000 per document text call (`with_max_total_tokens`). Text extraction skips discarded path coordinates. Each alternate font tried costs one token. A dictionary entry counts once for its value, and each container counts once when opened.

The parser accepts up to 150,000 indirect objects and counts 256 MiB of cross-reference scans per document. Text decoding counts input and output together across pages and font choices. The default is 128 MiB per extraction call (`with_max_text_decode_bytes`).

Page discovery counts up to 1,000,000 content references across pages (`with_max_content_references`). Each text call allows 256 MiB of content scans (`with_max_scan_bytes`), 32 MiB for inline image headers and unsuccessful searches (`with_max_inline_bytes`) and 100,000 form visits (`with_max_forms`). A complete inline image contributes its payload only to the scan count. The font helpers return a limit error for decoded text over 16 MiB. The document text limit is 16 MiB per call. Page discovery checks up to 10,000 new forms per page and the configured form limit overall. Page order is cached. Later calls have independent extraction counters.

The document allows 20,000 inline and indirect fonts combined (`with_max_fonts`) and 100,000 XMP nodes across packets (`with_max_total_xmp_nodes`). Each packet also has its own node limit.

The parser allows the file size plus 16 MiB of filtered stream input per document, including fallback decompression attempts. This allowance is separate from the decoded output cap. Both report the total decoded bytes limit error.
