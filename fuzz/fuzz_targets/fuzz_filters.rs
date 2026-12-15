#![no_main]

use laravel_rust_pdf_parser_core::{DecodeParams, FilterHelper, filters};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    const LIMIT: usize = 64 * 1024;
    for filter in FilterHelper::available_filters() {
        let _ = FilterHelper::decode_filter(filter, data, LIMIT);
    }
    if let Some((&first, rest)) = data.split_first() {
        let columns = usize::from((first & 0x1F).max(1));
        let params = DecodeParams {
            predictor: 12,
            columns,
            ..DecodeParams::default()
        };
        let _ = filters::decode_predictor(rest, params, LIMIT);
    }
});
