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
- **Bounded CMap and XMP parsing:** `ToUnicode` CMap `beginbfrange` spans are capped at `max_bfrange_span` (65,536) and total entries at `max_cmap_entries` (131,072). XMP XML parsing rejects `<!DOCTYPE` / `<!ENTITY` declarations (blocking XXE and billion-laughs expansion) and caps bytes (`max_xmp_bytes`), depth (`max_xmp_depth`), and nodes (`max_xmp_nodes`).
- **Memory safety:** Both library crates set `#![forbid(unsafe_code)]` and deny `clippy::unwrap_used` and `clippy::expect_used`. All traversal state is local to each call with zero global mutable state.

## What your application must still do

- **Validate file paths before `parse_file`:** Do not pass unsanitized user-controlled paths to `Parser::parse_file`. Load uploaded bytes through your storage layer and pass them to `Parser::parse_content`.
- **Tighten limits for multi-tenant uploads:** Lower `max_input_bytes`, `decode_memory_limit`, and `max_total_decoded_bytes` to match your worker memory budget, and set `retain_image_content = false` when only text or metadata is needed.
- **Enforce request timeouts and concurrency caps:** Apply standard web-worker request timeouts and upload size limits at the HTTP layer.

## Fuzzing and vulnerability reporting

Committed `cargo-fuzz` targets (`fuzz_parse_content`, `fuzz_filters`, `fuzz_cmap_and_xmp`) and synthetic seed corpora live under `fuzz/`. See the [threat model](../design/threat-model.md) for the full threat matrix and [SECURITY.md](../SECURITY.md) for private vulnerability reporting.

## Setting a worker budget

Stream byte limits return an error even when ordinary decoding errors are tolerated. The parser checks the page count when it opens the document. Each use of a content stream counts toward a separate page-content budget equal to the document decode cap. Empty entries cost one byte. This also applies when an indirect object holds an array of streams. The default allows 100,000 pages and 128 MiB of page content.

Each ToUnicode mapping counts toward the CMap entry limit, including replacements. A destination can contain up to 256 UTF-8 bytes. Form extraction follows the configured indirect reference depth up to 64 nested forms.

For uploads, run parsing and extraction in a worker process with a memory limit and a deadline. Terminate the worker if its deadline expires. The parser limits work by counting bytes, objects and references. It does not enforce a wall-clock deadline or interrupt a blocked file read.

## Work limits

Parser configuration requires positive limits. The defaults allow 32 MiB per stream and 128 MiB of decoded data per document. PHP defaults to unlimited decoding. The parser checks up to 750,000 scanned tokens, 64 filters per stream, 256 marked-content levels and 10,000 form visits during page traversal. Document text and retained CMap targets each have a 16 MiB allowance. Counts reflect scanned resources, including forms that a page might never draw. Repeated document page traversals consume the same token and form allowances. Document text calls share the output allowance. Direct page and object accessors do not provide a separate deadline or an output-size guarantee.
