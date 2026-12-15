#![no_main]

use laravel_rust_pdf_parser_core::{
    Config, Encoding, Header, ToUnicodeCMap, convert_pdf_doc_to_utf8, extract_xmp_metadata,
};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let config = Config::new()
        .with_max_bfrange_span(4096)
        .with_max_cmap_entries(8192)
        .with_max_xmp_bytes(256 * 1024)
        .with_max_xmp_depth(64)
        .with_max_xmp_nodes(2048);

    let _ = ToUnicodeCMap::parse(data, &config);
    let _ = extract_xmp_metadata(data, &config);
    let _ = convert_pdf_doc_to_utf8(data);
    if let Ok(header) = Header::parse(data, 64) {
        let _ = Encoding::from_header(&header);
        let _ = header.details(true);
    }
});
