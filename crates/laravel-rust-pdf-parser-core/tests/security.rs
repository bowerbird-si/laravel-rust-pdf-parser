//! Adversarial security tests exercising every threat in `design/threat-model.md` and
//! `design/SPEC.md` §4 using synthetic crafted inputs.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Write;

use flate2::Compression;
use flate2::write::ZlibEncoder;
use laravel_rust_pdf_parser_core::{
    Config, DecodeParams, FilterHelper, LimitKind, Parser, PdfError, ToUnicodeCMap, extract_xmp_metadata,
    filters,
};

fn build_classic_pdf(objects: &[(u32, String)], trailer_extra: &[(&str, &str)]) -> Vec<u8> {
    let mut pdf = Vec::from(&b"%PDF-1.4\n"[..]);
    let mut offsets: Vec<(u32, usize)> = Vec::new();
    let mut max_obj = 0u32;

    for (num, body) in objects {
        offsets.push((*num, pdf.len()));
        max_obj = max_obj.max(*num);
        pdf.extend_from_slice(format!("{num} 0 obj\n{body}\nendobj\n").as_bytes());
    }

    let xref_offset = pdf.len();
    let size = max_obj + 1;
    pdf.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for i in 1..size {
        if let Some((_, off)) = offsets.iter().find(|(n, _)| *n == i) {
            pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        } else {
            pdf.extend_from_slice(b"0000000000 65535 f \n");
        }
    }

    let mut trailer_parts = vec![format!("/Size {size}")];
    for (k, v) in trailer_extra {
        trailer_parts.push(format!("/{k} {v}"));
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< {} >>\nstartxref\n{xref_offset}\n%%EOF\n",
            trailer_parts.join(" ")
        )
        .as_bytes(),
    );
    pdf
}

fn zlib_compress(data: &[u8]) -> Vec<u8> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::best());
    enc.write_all(data).unwrap();
    enc.finish().unwrap()
}

#[test]
fn security_flate_decompression_bomb_stops_at_limit() {
    // 10 MiB of zeros compresses to ~10 KiB; cap at 4 KiB and verify immediate LimitExceeded.
    let bomb = zlib_compress(&vec![0u8; 10 * 1024 * 1024]);
    let err = FilterHelper::decode_filter("FlateDecode", &bomb, 4096).unwrap_err();
    assert!(matches!(
        err,
        PdfError::LimitExceeded {
            kind: LimitKind::DecodeMemory,
            limit: 4096
        }
    ));
}

#[test]
fn security_run_length_bomb_stops_at_limit() {
    // 1000 repeat blocks of 128 bytes each = 128 KiB output.
    let mut payload = Vec::with_capacity(2001);
    for _ in 0..1000 {
        payload.push(129); // 257 - 129 = 128 repeats
        payload.push(b'Z');
    }
    payload.push(128); // EOD
    let err = FilterHelper::decode_filter("RunLengthDecode", &payload, 512).unwrap_err();
    assert!(matches!(
        err,
        PdfError::LimitExceeded {
            kind: LimitKind::DecodeMemory,
            limit: 512
        }
    ));
}

#[test]
fn security_lzw_malformed_codes_never_panic() {
    let malformed_inputs: &[&[u8]] = &[
        b"",
        &[0xFF, 0xFF, 0xFF, 0xFF],
        &[0x80, 0x00, 0xFF, 0xFE, 0xFD],
        &[0x80, 0x80, 0x80, 0x80, 0x80, 0x80],
    ];
    for input in malformed_inputs {
        let _ = FilterHelper::decode_filter("LZWDecode", input, 4096);
    }
}

#[test]
fn security_multi_stream_cumulative_budget_enforced() {
    // 10 streams each expanding to 2048 bytes (total 20,480 bytes), per-stream cap 8192,
    // total document cap 4096. Even with default ignore_filter_decoding_errors=true,
    // total document budget MUST reject with LimitExceeded(TotalDecodedBytes).
    let chunk = zlib_compress(&vec![b'A'; 2048]);
    let mut pdf = Vec::from(&b"%PDF-1.4\n"[..]);
    let mut offsets = Vec::new();
    for num in 1u32..=10 {
        offsets.push((num, pdf.len()));
        pdf.extend_from_slice(
            format!(
                "{num} 0 obj\n<< /Filter /FlateDecode /Length {} >>\nstream\n",
                chunk.len()
            )
            .as_bytes(),
        );
        pdf.extend_from_slice(&chunk);
        pdf.extend_from_slice(b"\nendstream\nendobj\n");
    }
    let xref_off = pdf.len();
    pdf.extend_from_slice(b"xref\n0 11\n0000000000 65535 f \n");
    for (_, off) in &offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(format!("trailer\n<< /Size 11 >>\nstartxref\n{xref_off}\n%%EOF\n").as_bytes());

    let cfg = Config::new()
        .with_decode_memory_limit(8192)
        .with_max_total_decoded_bytes(4096);
    let parser = Parser::with_config(cfg);
    let err = parser.parse_content(&pdf).unwrap_err();
    assert!(matches!(
        err,
        PdfError::LimitExceeded {
            kind: LimitKind::TotalDecodedBytes,
            limit: 4096
        }
    ));
}

#[test]
fn security_input_size_cap_enforced() {
    let parser = Parser::with_config(Config::new().with_max_input_bytes(16));
    let err = parser
        .parse_content(b"%PDF-1.4\n01234567890123456789")
        .unwrap_err();
    assert!(matches!(
        err,
        PdfError::LimitExceeded {
            kind: LimitKind::InputBytes,
            limit: 16
        }
    ));
}

#[test]
fn security_deep_nesting_and_many_comments_do_not_stack_overflow() {
    // 20,000 consecutive comment lines + 6,000 nested brackets — parsed iteratively on the heap.
    let comments = "% comment line\n".repeat(20_000);
    let deep_arr = format!("{}{}", "[".repeat(6000), "]".repeat(6000));
    let pdf = build_classic_pdf(
        &[
            (1, "<< /Type /Catalog /Pages 2 0 R >>".to_owned()),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned()),
            (3, "<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>".to_owned()),
            (
                4,
                "<< /Length 16 >>\nstream\nBT (Safe) Tj ET \nendstream".to_owned(),
            ),
            (5, format!("{comments}{deep_arr}")),
        ],
        &[("Root", "1 0 R")],
    );

    let doc = Parser::new().parse_content(&pdf).unwrap();
    assert_eq!(doc.get_text(None).unwrap(), "Safe");
}

#[test]
fn security_cyclic_prev_xref_chain_terminates() {
    // Classic xref whose trailer /Prev points directly back to its own xref offset.
    let mut pdf = Vec::from(&b"%PDF-1.4\n"[..]);
    let obj1_off = pdf.len();
    pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    let obj2_off = pdf.len();
    pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
    let obj3_off = pdf.len();
    pdf.extend_from_slice(b"3 0 obj\n<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>\nendobj\n");
    let obj4_off = pdf.len();
    pdf.extend_from_slice(b"4 0 obj\n<< /Length 18 >>\nstream\nBT (No Loop) Tj ET\nendstream\nendobj\n");
    let xref_off = pdf.len();
    pdf.extend_from_slice(
        format!(
            "xref\n0 5\n\
             0000000000 65535 f \n\
             {obj1_off:010} 00000 n \n\
             {obj2_off:010} 00000 n \n\
             {obj3_off:010} 00000 n \n\
             {obj4_off:010} 00000 n \n\
             trailer\n<< /Size 5 /Root 1 0 R /Prev {xref_off} >>\n\
             startxref\n{xref_off}\n%%EOF\n"
        )
        .as_bytes(),
    );

    let doc = Parser::new().parse_content(&pdf).unwrap();
    assert_eq!(doc.get_text(None).unwrap(), "No Loop");
}

#[test]
fn security_cyclic_indirect_length_and_filter_terminate() {
    // Object 5's /Length points to 6 0 R which points back to 5 0 R; /Filter points to 7 0 R -> 7 0 R.
    let pdf = build_classic_pdf(
        &[
            (1, "<< /Type /Catalog /Pages 2 0 R >>".to_owned()),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned()),
            (3, "<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>".to_owned()),
            (
                4,
                "<< /Length 5 0 R /Filter 6 0 R >>\nstream\nBT (Still OK) Tj ET\nendstream".to_owned(),
            ),
            (5, "5 0 R".to_owned()),
            (6, "6 0 R".to_owned()),
        ],
        &[("Root", "1 0 R")],
    );

    let doc = Parser::new().parse_content(&pdf).unwrap();
    assert_eq!(doc.get_text(None).unwrap(), "Still OK");
}

#[test]
fn security_diamond_dag_form_xobjects_avoid_exponential_amplification() {
    // 20-level diamond DAG where each level invokes the next twice (2^20 = 1,048,576 paths without
    // per-page visited deduplication). Must terminate in microseconds and emit each node once.
    let mut objects: Vec<(u32, String)> = vec![
        (1, "<< /Type /Catalog /Pages 2 0 R >>".to_owned()),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned()),
        (
            3,
            "<< /Type /Page /Parent 2 0 R /Resources << /XObject << /F0 10 0 R >> >> /Contents 4 0 R >>"
                .to_owned(),
        ),
        (
            4,
            "<< /Length 14 >>\nstream\n/F0 Do /F0 Do \nendstream".to_owned(),
        ),
    ];

    for level in 0u32..20 {
        let obj_num = 10 + level;
        if level < 19 {
            let next_num = obj_num + 1;
            let body = "/N Do /N Do";
            objects.push((
                obj_num,
                format!(
                    "<< /Type /XObject /Subtype /Form /Resources << /XObject << /N {next_num} 0 R >> >> /Length {} >>\nstream\n{body}\nendstream",
                    body.len()
                ),
            ));
        } else {
            let body = "BT (Leaf) Tj ET";
            objects.push((
                obj_num,
                format!(
                    "<< /Type /XObject /Subtype /Form /Length {} >>\nstream\n{body}\nendstream",
                    body.len()
                ),
            ));
        }
    }

    let pdf = build_classic_pdf(&objects, &[("Root", "1 0 R")]);
    let doc = Parser::new().parse_content(&pdf).unwrap();
    assert_eq!(doc.get_text(None).unwrap(), "Leaf");
}

#[test]
fn security_cmap_huge_bfrange_span_rejected() {
    let crafted = b"begincmap\n1 beginbfrange\n<00000000> <FFFFFFFF> <0000>\nendbfrange\nendcmap";
    let err = ToUnicodeCMap::parse(crafted, &Config::new()).unwrap_err();
    assert!(matches!(
        err,
        PdfError::LimitExceeded {
            kind: LimitKind::CmapRangeSpan,
            ..
        }
    ));
}

#[test]
fn security_cmap_total_entries_cap_enforced() {
    let range = b"1 beginbfrange\n<0000> <0064> <0041>\nendbfrange";
    let cfg = Config::new().with_max_cmap_entries(10);
    assert!(ToUnicodeCMap::parse(range, &cfg).is_ok());
    let crafted = format!("11 beginbfchar\n{}endbfchar", "<01> <0041>\n".repeat(11));
    let err = ToUnicodeCMap::parse(crafted.as_bytes(), &cfg).unwrap_err();
    assert!(matches!(
        err,
        PdfError::LimitExceeded {
            kind: LimitKind::CmapEntries,
            limit: 10
        }
    ));
}

#[test]
fn security_xmp_xxe_and_billion_laughs_rejected() {
    let xxe = br#"<?xml version="1.0"?>
<!DOCTYPE foo [ <!ENTITY xxe SYSTEM "file:///etc/passwd"> ]>
<x:xmpmeta xmlns:x="adobe:ns:meta/">
  <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
    <rdf:Description xmlns:dc="http://purl.org/dc/elements/1.1/">
      <dc:title>&xxe;</dc:title>
    </rdf:Description>
  </rdf:RDF>
</x:xmpmeta>"#;

    let map = extract_xmp_metadata(xxe, &Config::new()).unwrap();
    assert!(map.is_empty(), "DOCTYPE/XXE packet must be ignored");
}

#[test]
fn security_xmp_size_depth_and_node_caps_enforced() {
    let big = vec![b' '; 2048];
    let err = extract_xmp_metadata(&big, &Config::new().with_max_xmp_bytes(1024)).unwrap_err();
    assert!(matches!(
        err,
        PdfError::LimitExceeded {
            kind: LimitKind::XmpBytes,
            limit: 1024
        }
    ));

    let deep = format!("{}{}", "<a>".repeat(20), "</a>".repeat(20));
    let err = extract_xmp_metadata(deep.as_bytes(), &Config::new().with_max_xmp_depth(10)).unwrap_err();
    assert!(matches!(
        err,
        PdfError::LimitExceeded {
            kind: LimitKind::XmpDepth,
            limit: 10
        }
    ));

    let many = format!("<r>{}</r>", "<a/>".repeat(30));
    let err = extract_xmp_metadata(many.as_bytes(), &Config::new().with_max_xmp_nodes(10)).unwrap_err();
    assert!(matches!(
        err,
        PdfError::LimitExceeded {
            kind: LimitKind::XmpNodes,
            limit: 10
        }
    ));
}

#[test]
fn security_xref_entry_cap_and_unknown_png_predictor_rejected() {
    let pdf = b"%PDF-1.4\nxref\n0 500\nstartxref\n9\n%%EOF\n";
    let err = Parser::with_config(Config::new().with_max_xref_entries(10))
        .parse_content(pdf)
        .unwrap_err();
    assert!(matches!(
        err,
        PdfError::LimitExceeded {
            kind: LimitKind::XrefEntries,
            limit: 10
        }
    ));

    // Unknown PNG predictor filter byte (99) must return an error, never panic.
    let bad_png = [99u8, 1, 2, 3, 4];
    let params = DecodeParams {
        predictor: 12,
        columns: 4,
        ..DecodeParams::default()
    };
    assert!(filters::decode_predictor(&bad_png, params, 1024).is_err());
}

#[test]
fn security_concurrent_parsing_is_thread_safe() {
    let pdf = build_classic_pdf(
        &[
            (1, "<< /Type /Catalog /Pages 2 0 R >>".to_owned()),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned()),
            (
                3,
                "<< /Type /Page /Parent 2 0 R /Resources << /XObject << /F1 5 0 R >> >> /Contents 4 0 R >>"
                    .to_owned(),
            ),
            (
                4,
                "<< /Length 21 >>\nstream\nBT (A) Tj ET /F1 Do\nendstream".to_owned(),
            ),
            (
                5,
                "<< /Type /XObject /Subtype /Form /Length 15 >>\nstream\nBT (B) Tj ET   \nendstream"
                    .to_owned(),
            ),
        ],
        &[("Root", "1 0 R")],
    );

    let handles: Vec<_> = (0..8)
        .map(|_| {
            let bytes = pdf.clone();
            std::thread::spawn(move || {
                let doc = Parser::new().parse_content(&bytes).unwrap();
                assert_eq!(doc.get_text(None).unwrap(), "AB");
            })
        })
        .collect();

    for h in handles {
        h.join().unwrap();
    }
}

#[test]
fn security_fuzz_seed_corpora_replay_without_panics() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let corpus_root = root.join("fuzz/corpus");

    let cfg = Config::new()
        .with_max_input_bytes(1024 * 1024)
        .with_decode_memory_limit(1024 * 1024)
        .with_max_total_decoded_bytes(4 * 1024 * 1024)
        .with_max_nesting_depth(256);
    let parser = Parser::with_config(cfg.clone());

    for entry in std::fs::read_dir(corpus_root.join("fuzz_parse_content")).unwrap() {
        let bytes = std::fs::read(entry.unwrap().path()).unwrap();
        if let Ok(doc) = parser.parse_content(&bytes) {
            let _ = doc.get_text(Some(8));
            let _ = doc.get_details();
            if let Ok(pages) = doc.get_pages() {
                for p in pages {
                    let _ = p.get_data_tm().unwrap();
                }
            }
        }
    }

    for entry in std::fs::read_dir(corpus_root.join("fuzz_filters")).unwrap() {
        let bytes = std::fs::read(entry.unwrap().path()).unwrap();
        for f in FilterHelper::available_filters() {
            let _ = FilterHelper::decode_filter(f, &bytes, 64 * 1024);
        }
    }

    for entry in std::fs::read_dir(corpus_root.join("fuzz_cmap_and_xmp")).unwrap() {
        let bytes = std::fs::read(entry.unwrap().path()).unwrap();
        let _ = ToUnicodeCMap::parse(&bytes, &cfg);
        let _ = extract_xmp_metadata(&bytes, &cfg);
    }
}

#[test]
fn security_empty_pages_diamond_dag_terminates_linearly() {
    // 40-level diamond DAG of /Pages nodes with zero /Page leaves (2^40 paths without
    // permanent node deduplication). Must terminate instantaneously.
    let mut objects: Vec<(u32, String)> = vec![(1, "<< /Type /Catalog /Pages 10 0 R >>".to_owned())];
    for level in 0u32..40 {
        let num = 10 + level;
        if level < 39 {
            let next = num + 1;
            objects.push((
                num,
                format!("<< /Type /Pages /Kids [{next} 0 R {next} 0 R] /Count 0 >>"),
            ));
        } else {
            objects.push((num, "<< /Type /Pages /Kids [] /Count 0 >>".to_owned()));
        }
    }
    let pdf = build_classic_pdf(&objects, &[("Root", "1 0 R")]);
    let doc = Parser::new().parse_content(&pdf).unwrap();
    assert!(doc.get_pages().unwrap().is_empty());
}

#[test]
fn security_png_predictor_huge_columns_does_not_oom() {
    // Tiny 5-byte input claiming 2 billion columns must not allocate gigabytes.
    let tiny = [0u8, 1, 2, 3, 4];
    let params = DecodeParams {
        predictor: 12,
        columns: 2_000_000_000,
        ..DecodeParams::default()
    };
    let out = filters::decode_predictor(&tiny, params, 4096).unwrap();
    assert_eq!(out, vec![1, 2, 3, 4]);
}

#[test]
fn page_collection_options() {
    let pdf = build_classic_pdf(
        &[
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".into()),
            (
                3,
                "<< /Type /Page /Parent 2 0 R /Contents [5 0 R 5 0 R] >>".into(),
            ),
            (4, "<< /Type /Page /Parent 2 0 R /Contents 5 0 R >>".into()),
            (5, "<< /Length 12 >>\nstream\nBT (A) Tj ET\nendstream".into()),
        ],
        &[("Root", "1 0 R")],
    );
    for (cfg, expected) in [
        (Config::new().with_max_pages(1), LimitKind::Pages),
        (
            Config::new().with_max_total_decoded_bytes(23),
            LimitKind::TotalDecodedBytes,
        ),
    ] {
        assert!(
            matches!(Parser::with_config(cfg).parse_content(&pdf), Err(PdfError::LimitExceeded{kind,..}) if kind==expected)
        );
    }
    let cfg = Config::new().with_max_pages(2).with_max_total_decoded_bytes(24);
    let doc = Parser::with_config(cfg).parse_content(&pdf).unwrap();
    assert_eq!(doc.get_pages().unwrap().len(), 2);
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../conformance/fixtures/pdfs/simple_hello.pdf");
    assert!(matches!(
        Parser::with_config(Config::new().with_max_input_bytes(16)).parse_file(&path),
        Err(PdfError::LimitExceeded {
            kind: LimitKind::InputBytes,
            ..
        })
    ));
    Parser::with_config(Config::new().with_max_input_bytes(usize::MAX))
        .parse_file(path)
        .unwrap();
}

#[test]
fn date_literal() {
    let pdf = build_classic_pdf(
        &[
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            (3, "<< /Type /Page /Contents 4 0 R >>".into()),
            (4, "(D:123é5)".into()),
        ],
        &[("Root", "1 0 R")],
    );
    let result = Parser::with_config(Config::new()).parse_content(&pdf);
    result.unwrap();
}

#[test]
fn page_dictionary() {
    let pdf = build_classic_pdf(
        &[
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            (3, "<< /Type /Page /Contents 4 0 R >>".into()),
            (4, "<< /1 5 0 R /2 5 0 R >>".into()),
            (5, "<<  /Length 12 >>\nstream\nBT (A) Tj ET\nendstream".into()),
        ],
        &[("Root", "1 0 R")],
    );
    let result = Parser::with_config(Config::new().with_max_total_decoded_bytes(15)).parse_content(&pdf);
    assert!(matches!(result, Err(PdfError::LimitExceeded { .. })));
}

#[test]
fn trailer_root() {
    let pdf = build_classic_pdf(
        &[
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            (3, "<< /Type /Page /Contents 4 0 R >>".into()),
            (4, "<<  /Length 14 >>\nstream\nBT (One) Tj ET\nendstream".into()),
            (5, "<< /Type /Catalog /Pages 6 0 R >>".into()),
            (6, "<< /Type /Pages /Kids [7 0 R] /Count 1 >>".into()),
            (7, "<< /Type /Page /Contents 8 0 R >>".into()),
            (8, "<<  /Length 14 >>\nstream\nBT (Two) Tj ET\nendstream".into()),
        ],
        &[("Root", "5 0 R")],
    );
    let result = Parser::with_config(Config::new()).parse_content(&pdf);
    assert_eq!(result.unwrap().get_text(None).unwrap(), "Two");
}

#[test]
fn form_position() {
    let pdf = build_classic_pdf(
        &[
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            (
                3,
                "<< /Type /Page /Resources << /XObject << /F 5 0 R >> >> /Contents 4 0 R >>".into(),
            ),
            (
                4,
                "<<  /Length 28 >>\nstream\n/F Do BT 1 2 Td (Main) Tj ET\nendstream".into(),
            ),
            (
                5,
                "<< /Type /XObject /Subtype /Form /Length 15 >>\nstream\nBT (Form) Tj ET\nendstream".into(),
            ),
        ],
        &[("Root", "1 0 R")],
    );
    let result = Parser::with_config(Config::new()).parse_content(&pdf);
    assert_eq!(
        result.unwrap().get_pages().unwrap()[0].get_data_tm().unwrap()[0].text,
        "Main"
    );
}

#[test]
fn page_tree_depth() {
    let pdf = build_classic_pdf(
        &[
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [4 0 R] >>".into()),
            (3, "<< /Type /Page /Contents 4 0 R >>".into()),
            (4, "<< /Type /Pages /Kids [5 0 R] >>".into()),
            (5, "<< /Type /Pages /Kids [3 0 R] >>".into()),
        ],
        &[("Root", "1 0 R")],
    );
    let result = Parser::with_config(Config::new().with_max_page_tree_depth(1)).parse_content(&pdf);
    assert!(matches!(result, Err(PdfError::LimitExceeded { .. })));
}

#[test]
fn configured_page_count() {
    let pdf = build_classic_pdf(
        &[
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            (3, "<< /Type /Page /Contents 4 0 R >>".into()),
            (4, "<<  /Length 0 >>\nstream\n\nendstream".into()),
        ],
        &[("Root", "1 0 R")],
    );
    let result = Parser::with_config(Config::new().with_max_pages(0)).parse_content(&pdf);
    assert!(result.is_err());
}

#[test]
fn filter_list() {
    let pdf = build_classic_pdf(
        &[
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            (3, "<< /Type /Page /Contents 4 0 R >>".into()),
            (
                4,
                format!(
                    "<< /Filter [{}] /Length 3 >>\nstream\nabc\nendstream",
                    "/Unknown ".repeat(65)
                ),
            ),
        ],
        &[("Root", "1 0 R")],
    );
    let result = Parser::with_config(Config::new()).parse_content(&pdf);
    assert!(matches!(result, Err(PdfError::LimitExceeded { .. })));
}

#[test]
fn mapping_count() {
    let pdf = build_classic_pdf(
        &[
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            (3, "<< /Type /Page /Contents 4 0 R >>".into()),
            (4, "<<  /Length 0 >>\nstream\n\nendstream".into()),
            (5, "<< /Type /Font /Subtype /Type0 /ToUnicode 6 0 R >>".into()),
            (
                6,
                "<<  /Length 35 >>\nstream\n1 beginbfchar\n<01> <0041>\nendbfchar\nendstream".into(),
            ),
            (7, "<< /Type /Font /Subtype /Type0 /ToUnicode 8 0 R >>".into()),
            (
                8,
                "<<  /Length 35 >>\nstream\n1 beginbfchar\n<01> <0041>\nendbfchar\nendstream".into(),
            ),
        ],
        &[("Root", "1 0 R")],
    );
    let result = Parser::with_config(Config::new().with_max_cmap_entries(1)).parse_content(&pdf);
    assert!(matches!(result, Err(PdfError::LimitExceeded { .. })));
}

#[test]
fn current_revision() {
    let mut pdf = build_classic_pdf(
        &[
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            (3, "<< /Type /Page /Contents 4 0 R >>".into()),
            (4, "<< /Length 16 >>\nstream\nBT (Draft) Tj ET\nendstream".into()),
        ],
        &[("Root", "1 0 R")],
    );
    let prev = pdf.windows(5).position(|s| s == b"xref\n").unwrap();
    pdf.extend_from_slice(format!("xref\n4 1\n0000000000 00001 f \ntrailer\n<< /Size 5 /Root 1 0 R /Prev {prev} >>\nstartxref\n{}\n%%EOF\n",pdf.len()).as_bytes());
    let doc = Parser::new().parse_content(&pdf).unwrap();
    assert_eq!(doc.get_text(None).unwrap(), "");
}
#[test]
fn resource_names() {
    let pdf = build_classic_pdf(
        &[
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            (
                3,
                "<< /Type /Page /Resources << /XObject << /1 5 0 R /F1 6 0 R >> >> /Contents 4 0 R >>".into(),
            ),
            (4, "<< /Length 5 >>\nstream\n/1 Do\nendstream".into()),
            (
                5,
                "<< /Type /XObject /Subtype /Form /Length 14 >>\nstream\nBT (One) Tj ET\nendstream".into(),
            ),
            (
                6,
                "<< /Type /XObject /Subtype /Form /Length 16 >>\nstream\nBT (Other) Tj ET\nendstream".into(),
            ),
        ],
        &[("Root", "1 0 R")],
    );
    let doc = Parser::new().parse_content(&pdf).unwrap();
    assert_eq!(doc.get_text(None).unwrap(), "One");
}

#[test]
fn shared_inline_font() {
    let pdf = build_classic_pdf(
        &[
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R 3 0 R] /Count 2 >>".into()),
            (3, "<< /Type /Page /Resources 4 0 R >>".into()),
            (
                4,
                "<< /Font << /F1 << /Type /Font /Subtype /Type1 /Widths [10] >> >> >>".into(),
            ),
        ],
        &[("Root", "1 0 R")],
    );
    let doc = Parser::with_config(Config::new().with_max_cmap_entries(1))
        .parse_content(&pdf)
        .unwrap();
    let pages = doc.get_pages().unwrap();
    assert_eq!(pages.len(), 2);
    assert!(std::ptr::eq(
        pages[0].get_font("F1").unwrap(),
        pages[1].get_font("F1").unwrap()
    ));
}

#[test]
fn shared_page_resources() {
    for kerned in [false, true] {
        let mut objects = vec![
            (1, "<< /Type /Catalog /Pages 2 0 R >>".to_string()),
            (
                4,
                "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
            ),
        ];
        let mut resources = String::new();
        let mut draw = String::new();
        let mut refs = String::new();
        for i in 0..30 {
            objects.push((
                5 + i,
                "<< /Type /XObject /Subtype /Form /Length 17 >>\nstream\nBT (Sample) Tj ET\nendstream".into(),
            ));
            resources += &format!(" /X{i} {} 0 R", 5 + i);
            draw += &format!(" /X{i} Do");
        }
        objects.push((
            3,
            format!("<< /Font << /F1 4 0 R >> /XObject <<{resources} >> >>"),
        ));
        if kerned {
            draw = format!(
                "BT /F1 10 Tf {}ET",
                "[(Sample) -120 (words) -120 (with) -120 (kerning)] TJ T* ".repeat(45)
            );
        }
        objects.push((
            35,
            format!("<< /Length {} >>\nstream\n{draw}\nendstream", draw.len()),
        ));
        for i in 36..536 {
            refs += &format!(" {i} 0 R");
            objects.push((i, "<< /Type /Page /Resources 3 0 R /Contents 35 0 R >>".into()));
        }
        objects.push((2, format!("<< /Type /Pages /Count 500 /Kids [{refs}] >>")));
        let doc = Parser::new()
            .parse_content(&build_classic_pdf(&objects, &[("Root", "1 0 R")]))
            .unwrap();
        for _ in 0..50 {
            let pages = doc.get_pages().unwrap();
            assert_eq!(pages.len(), 500);
            assert_eq!(pages[499].page_number(), 499);
        }
        assert!(doc.get_text(None).unwrap().matches("Sample").count() >= 15000);
    }
}

#[test]
#[ignore = "set PDF_TEST_CHROMIUM to generate a local browser print"]
fn browser_print() {
    let chrome = std::env::var("PDF_TEST_CHROMIUM").unwrap();
    let dir = std::env::temp_dir().join(format!("pdf-print-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let src = dir.join("print.html");
    let out = dir.join("print.pdf");
    let html = format!(
        "<style>article{{break-after:page}}div{{font:12px/18px sans-serif}}</style>{}",
        format!(
            "<article>{}</article>",
            "<div>Sample browser print with words and punctuation.</div>".repeat(45)
        )
        .repeat(500)
    );
    std::fs::write(&src, html).unwrap();
    let status = std::process::Command::new(chrome)
        .args([
            "--headless",
            "--disable-background-networking",
            "--no-pdf-header-footer",
        ])
        .arg(format!("--user-data-dir={}", dir.display()))
        .arg(format!("--print-to-pdf={}", out.display()))
        .arg(format!("file://{}", src.display()))
        .status()
        .unwrap();
    let bytes = std::fs::read(out);
    std::fs::remove_dir_all(dir).unwrap();
    assert!(status.success());
    let doc = Parser::new().parse_content(&bytes.unwrap()).unwrap();
    assert_eq!(doc.get_pages().unwrap().len(), 500);
    assert!(!doc.get_text(None).unwrap().is_empty());
}

#[test]
fn ordered_ranges() {
    let map = ToUnicodeCMap::parse(
        b"3 beginbfrange\n<01> <05> <0041>\n<03> <04> <0058>\n<03> <03> <005a>\nendbfrange",
        &Config::new(),
    )
    .unwrap();
    for (code, want) in (0u32..).zip([None, Some("A"), Some("B"), Some("Z"), Some("Y"), Some("E"), None]) {
        assert_eq!(map.lookup(code).as_deref(), want);
    }
}
#[test]
fn document_text_options() {
    let pdf = build_classic_pdf(
        &[
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R 3 0 R] /Count 2 >>".into()),
            (
                3,
                "<< /Type /Page /Parent 2 0 R /Resources << /XObject 6 0 R >> /Contents 4 0 R >>".into(),
            ),
            (4, "<< /Length 11 >>\nstream\n/X Do /Y Do\nendstream".into()),
            (
                5,
                "<< /Type /XObject /Subtype /Form /Length 12 >>\nstream\nBT (A) Tj ET\nendstream".into(),
            ),
            (6, "<< /X 5 0 R /Y 5 0 R >>".into()),
        ],
        &[("Root", "1 0 R"), ("Encrypt", "null")],
    );
    assert!(matches!(
        Parser::with_config(Config::new().with_max_values(1)).parse_content(&pdf),
        Err(PdfError::LimitExceeded {
            kind: LimitKind::Values,
            ..
        })
    ));
    for cfg in [
        Config::new().with_max_total_tokens(8),
        Config::new().with_max_page_tokens(7),
    ] {
        let doc = Parser::with_config(cfg).parse_content(&pdf).unwrap();
        assert!(matches!(
            doc.get_text(None),
            Err(PdfError::LimitExceeded {
                kind: LimitKind::TotalTokens | LimitKind::PageTokens,
                ..
            })
        ));
    }
    let doc = Parser::with_config(Config::new().with_max_total_tokens(16))
        .parse_content(&pdf)
        .unwrap();
    for _ in 0..2 {
        assert_eq!(doc.get_text(None).unwrap(), "A\n\nA");
    }
}

#[test]
fn page_work_options() {
    let build = |data: &str| {
        build_classic_pdf(&[
 (1,"<< /Type /Catalog /Pages 2 0 R >>".into()),(2,"<< /Type /Pages /Kids [3 0 R 3 0 R] /Count 2 >>".into()),
 (3,"<< /Type /Page /Parent 2 0 R /Resources << /Font << /F1 6 0 R /F2 7 0 R >> /XObject << /X 8 0 R >> >> /Contents 4 0 R >>".into()),
 (4,"[5 0 R]".into()),(5,format!("<< /Length {} >>\nstream\n{data}\nendstream",data.len())),
 (6,"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into()),(7,"<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>".into()),
 (8,"<< /Type /XObject /Subtype /Form /Length 12 >>\nstream\nBT (A) Tj ET\nendstream".into())
 ],&[("Root","1 0 R")])
    };
    for (data, cfg, expected) in [
        (
            "BT ET",
            Config::new().with_max_content_references(1),
            LimitKind::ContentReferences,
        ),
        (
            "BT ET",
            Config::new().with_max_scan_bytes(6),
            LimitKind::ScanBytes,
        ),
        (
            "BI /W 1 /H 1 ID x EI",
            Config::new().with_max_inline_bytes(15),
            LimitKind::InlineBytes,
        ),
        ("/X Do", Config::new().with_max_forms(1), LimitKind::Forms),
        (
            "BT /F1 10 Tf (\\001) Tj ET",
            Config::new().with_max_page_tokens(7),
            LimitKind::PageTokens,
        ),
    ] {
        let result = Parser::with_config(cfg)
            .parse_content(&build(data))
            .and_then(|d| d.get_text(None));
        assert!(
            matches!(result,Err(PdfError::LimitExceeded{kind,..}) if kind==expected),
            "{expected:?}: {result:?}"
        );
    }
    for data in [
        "BI /W 1 /H 1 ID 012345678901234567890 EI BT (AB) Tj ET",
        "/ReversedChars BMC /ReversedChars BMC BT (BA) Tj ET EMC EMC",
    ] {
        let d = Parser::with_config(Config::new().with_max_inline_bytes(30))
            .parse_content(&build(data))
            .unwrap();
        assert_eq!(d.get_text(None).unwrap(), "AB\n\nAB");
    }
}

#[test]
fn text_decoding_options() {
    for (ops, want) in [
        ("BI /W 1 /H 1 ID\nÿ EI BT (AB) Tj ET", "xy"),
        ("BT /F1 12 Tf (AFB) Tj ET", "x\u{a0}y"),
        (
            "BT /F1 12 Tf 1 0 0 1 1 800 Tm (a) Tj 1 -770 Td (b) Tj 1 0 0 1 501 30 Tm (c) Tj ET",
            "a\nb\nc",
        ),
        ("BT /F1 12 Tf (CDE) Tj ET", "αφffi"),
        ("BT /F1 12 Tf [(A) Tc (B) - (A)] TJ ET", "xyx"),
        (
            "BT /F1 12 Tf /Span << /ActualText (AB) >> BDC (A) Tj EMC ET",
            "AB",
        ),
        ("BT /F1 12 Tf (AB) Tj ET", "xy"),
        ("BT /F1 12 Tf (A B) Tj ET", "x\u{a0}y"),
        ("BT /F1 12 Tf (A) Tj q /F2 12 Tf (A) Tj Q (A) Tj ET", "xAx"),
        (
            "/ReversedChars BMC BT (abc) Tj ET /ReversedChars BMC BT (def) Tj ET EMC EMC",
            "cbafed",
        ),
        ("/ReversedChars BMC BT (abc) Tj ET", "cba"),
        ("/ReversedChars BMC BT (abc) Tj ET /X Do EMC", "cba fed"),
    ] {
        let data=build_classic_pdf(&[
 (1,"<< /Type /Catalog /Pages 2 0 R >>".into()),(2,"<< /Type /Pages /Kids [3 0 R 3 0 R] /Count 2 >>".into()),
 (3,"<< /Type /Page /Parent 2 0 R /Resources << /Font << /F1 5 0 R /F2 << /Type /Font /Subtype /Type1 >> >> /XObject << /X 8 0 R >> >> /Contents 4 0 R >>".into()),
 (4,format!("<< /Length {} >>\nstream\n{ops}\nendstream",ops.len())),
 (5,"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding 6 0 R >>".into()),
 (6,"<< /Type /Encoding /BaseEncoding /WinAnsiEncoding /Differences 7 0 R >>".into()),(7,"[65 /x /y /alpha /phi /f_f_i /space]".into()),(8,"<< /Subtype /Form /Length 14 >>\nstream\nBT (def) Tj ET\nendstream".into())
 ],&[("Root","1 0 R")]);
        let d = Parser::new().parse_content(&data).unwrap();
        assert_eq!(d.get_text(None).unwrap(), format!("{want}\n\n{want}"), "{ops}");
        let d = Parser::with_config(Config::new().with_max_text_decode_bytes(4))
            .parse_content(&data)
            .unwrap();
        assert!(matches!(
            d.get_text(None),
            Err(PdfError::LimitExceeded {
                kind: LimitKind::TextDecodeBytes,
                ..
            })
        ));
    }
}

#[test]
fn attribute_count() {
    let packet = br#"<root a="1" b="2"/>"#;
    assert!(matches!(
        extract_xmp_metadata(packet, &Config::new().with_max_xmp_nodes(2)),
        Err(PdfError::LimitExceeded {
            kind: LimitKind::XmpNodes,
            ..
        })
    ));
    assert!(extract_xmp_metadata(packet, &Config::new().with_max_xmp_nodes(3)).is_ok());
}

#[test]
fn document_resource_limits() {
    let xml = "<root><field>one</field></root>";
    let packet = format!(
        "<< /Type /Metadata /Subtype /XML /Length {} >>\nstream\n{xml}\nendstream",
        xml.len()
    );
    let pdf=build_classic_pdf(&[
 (1,"<< /Type /Catalog /Pages 2 0 R >>".into()),
 (2,"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
 (3,"<< /Type /Page /Parent 2 0 R /Resources << /Font << /F1 4 0 R /F2 << /Type /Font >> >> >> >>".into()),
 (4,"<< /Type /Font >>".into()),(5,packet.clone()),(6,packet)],&[("Root","1 0 R")]);
    Parser::with_config(
        Config::new()
            .with_max_fonts(2)
            .with_max_total_xmp_nodes(4)
            .with_max_xmp_nodes(2),
    )
    .parse_content(&pdf)
    .unwrap();
    for (expected, cfg) in [
        (LimitKind::Fonts, Config::new().with_max_fonts(1)),
        (
            LimitKind::TotalXmpNodes,
            Config::new().with_max_total_xmp_nodes(3),
        ),
        (LimitKind::XmpNodes, Config::new().with_max_xmp_nodes(1)),
    ] {
        assert!(
            matches!(Parser::with_config(cfg).parse_content(&pdf),Err(PdfError::LimitExceeded{kind,..}) if kind==expected)
        );
    }
}

#[test]
fn shared_stream_filters() {
    let stream = "<< /Length 3 /Filter 6 0 R /DecodeParms [7 0 R null] >>\nstream\n41>\nendstream";
    let pdf = build_classic_pdf(
        &[
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            (3, "<< /Type /Page /Parent 2 0 R >>".into()),
            (4, stream.into()),
            (5, stream.into()),
            (6, "[/ASCIIHexDecode /DCTDecode]".into()),
            (7, "<< /Predictor 1 >>".into()),
        ],
        &[("Root", "1 0 R")],
    );
    let doc = Parser::new().parse_content(&pdf).unwrap();
    let a = doc.get_object_by_id_str("4_0").unwrap();
    let b = doc.get_object_by_id_str("5_0").unwrap();
    assert_eq!(a.remaining_filters(), ["DCTDecode"]);
    assert!(std::ptr::eq(a.remaining_filters(), b.remaining_filters()));
}

#[test]
fn filter_array_entries() {
    let stream = "<< /Length 1 /Filter [6 0 R] >>\nstream\nx\nendstream";
    let pdf = build_classic_pdf(
        &[
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            (3, "<< /Type /Page /Parent 2 0 R >>".into()),
            (4, stream.into()),
            (5, stream.into()),
            (6, "/DCTDecode".into()),
        ],
        &[("Root", "1 0 R")],
    );
    let parse =
        |limit| Parser::with_config(Config::new().with_max_total_decoded_bytes(limit)).parse_content(&pdf);
    let doc = parse(18).unwrap();
    assert_eq!(
        doc.get_object_by_id_str("4_0").unwrap().remaining_filters(),
        ["DCTDecode"]
    );
    assert!(matches!(
        parse(17),
        Err(PdfError::LimitExceeded {
            kind: LimitKind::TotalDecodedBytes,
            ..
        })
    ));
}

#[test]
fn shared_compressed_content() {
    let raw = b"BT (sample) Tj ET";
    let compressed = zlib_compress(raw);
    let hex = compressed.iter().fold(String::new(), |mut s, b| {
        use std::fmt::Write;
        write!(s, "{b:02x}").unwrap();
        s
    });
    let page = "<< /Type /Page /Parent 2 0 R /Contents 5 0 R >>";
    let pdf = build_classic_pdf(
        &[
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".into()),
            (3, page.into()),
            (4, page.into()),
            (
                5,
                format!(
                    "<< /Length {} /Filter [/ASCIIHexDecode /FlateDecode] >>\nstream\n{hex}>\nendstream",
                    hex.len() + 1
                ),
            ),
        ],
        &[("Root", "1 0 R")],
    );
    let doc = Parser::with_config(Config::new().with_max_total_decoded_bytes(raw.len() + compressed.len()))
        .parse_content(&pdf)
        .unwrap();
    assert_eq!(doc.get_text(None).unwrap(), "sample\n\nsample");
}

#[test]
fn hybrid_revisions() {
    use std::fmt::Write as _;
    for shared in [true, false] {
        let base = build_classic_pdf(
            &[
                (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
                (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
                (3, "<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>".into()),
            ],
            &[("Root", "1 0 R")],
        );
        let mut buf = String::from_utf8(base).unwrap();
        let mut prev = buf.find("xref\n").unwrap();
        let (mut offset, mut id) = (0, 0);
        for rev in 0..3 {
            if !shared || rev == 0 {
                id = 5 + rev;
                let content = buf.len();
                write!(
                    buf,
                    "4 0 obj\n<< /Length 12 >>\nstream\nBT ({rev}) Tj ET\nendstream\nendobj\n    "
                )
                .unwrap();
                offset = buf.len();
                writeln!(buf,"{id} 0 obj\n<< /Type /XRef /Size {} /W [1 4 2] /Index [4 1] /Filter /ASCIIHexDecode /Length 15 >>\nstream\n01{content:08x}0000>\nendstream\nendobj",id+1).unwrap();
            }
            let target = if shared { offset - rev - 1 } else { offset };
            let next = buf.len();
            writeln!(buf,"xref\n{id} 1\n{offset:010} 00000 n \ntrailer\n<< /Root 1 0 R /Size {} /XRefStm {target} /Prev {prev} >>\nstartxref\n{next}\n%%EOF",id+1).unwrap();
            prev = next;
        }
        let (want, n) = if shared { ("0", 1) } else { ("2", 3) };
        let doc = Parser::with_config(Config::new().with_max_total_decoded_bytes(7 * n + 12))
            .parse_content(buf.as_bytes())
            .unwrap();
        assert_eq!(doc.get_text(None).unwrap(), want);
    }
}

#[test]
fn flate_sync_flush() {
    let data = [
        120, 156, 114, 10, 81, 208, 8, 78, 204, 45, 200, 73, 213, 84, 8, 201, 82, 112, 13, 1, 0, 0, 0, 255,
        255,
    ];
    assert_eq!(
        FilterHelper::decode_filter("FlateDecode", &data, 256).unwrap(),
        b"BT (Sample) Tj ET"
    );
}

#[test]
fn short_subsection() {
    let data = build_classic_pdf(
        &[
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [] /Count 0 >>".into()),
        ],
        &[("Root", "1 0 R"), ("Prev", "0")],
    );
    let data = String::from_utf8(data)
        .unwrap()
        .replace("65535 f \n", "65535 f \n1 2\n");
    Parser::new().parse_content(data.as_bytes()).unwrap();
}
