#![no_main]

use laravel_rust_pdf_parser_core::{Config, Parser};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let config = Config::new()
        .with_max_input_bytes(1024 * 1024)
        .with_decode_memory_limit(1024 * 1024)
        .with_max_total_decoded_bytes(4 * 1024 * 1024)
        .with_max_xref_entries(10_000)
        .with_max_objects(10_000)
        .with_max_nesting_depth(256)
        .with_max_bfrange_span(4096)
        .with_max_cmap_entries(8192)
        .with_max_xmp_bytes(256 * 1024)
        .with_max_xmp_depth(64)
        .with_max_xmp_nodes(2048);

    let parser = Parser::with_config(config);
    if let Ok(doc) = parser.parse_content(data) {
        let _ = doc.get_text(Some(8));
        let _ = doc.get_details();
        if let Ok(pages) = doc.get_pages() {
            for page in pages.into_iter().take(4) {
                let _ = page.get_text();
                let _ = page.get_text_array();
                let _ = page.get_data_tm();
                let _ = page.get_details(false);
            }
        }
    }
});
