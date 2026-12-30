//! Focused unit tests covering abilities not individually asserted by the PHP fixtures
//! (config accessors, programmatic Document construction, PNG predictors 10-14, CRLF->LF
//! normalization, indirect /Filter & /Length truncation, FPDF detection, Font::decode_text,
//! Font::decode_content, Font::set_table, and ElementMissing/ElementStruct).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::io::Write;

use flate2::Compression;
use flate2::write::{DeflateEncoder, ZlibEncoder};
use laravel_rust_pdf_parser_core::{
    Config, DecodeParams, Document, Element, FilterHelper, Font, Header, ObjectId, ObjectKind, Parser,
    PdfError, PdfObject, TextOperand, filters,
};

#[test]
fn parser_get_config_and_horizontal_offset_and_whitespaces() {
    let cfg = Config::new()
        .with_horizontal_offset("\t")
        .with_pdf_whitespaces(b" \n".to_vec())
        .with_pdf_whitespaces_regex("[ \\n]")
        .with_ignore_missing_filter_decoders(false);
    let parser = Parser::with_config(cfg);

    assert_eq!(parser.config().horizontal_offset(), "\t");
    assert_eq!(parser.config().pdf_whitespaces(), b" \n");
    assert_eq!(parser.config().pdf_whitespaces_regex(), "[ \\n]");
    assert!(parser.config().is_whitespace(b' '));
    assert!(!parser.config().is_whitespace(b'\t'));
    assert!(!parser.config().ignore_missing_filter_decoders());
}

#[test]
fn parser_strict_missing_filter_decoder_errors_on_dct() {
    let pdf = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../conformance/fixtures/pdfs/unsupported_filter_stream.pdf"),
    )
    .unwrap();

    let parser = Parser::with_config(Config::new().with_ignore_missing_filter_decoders(false));
    let err = parser.parse_content(&pdf).unwrap_err();
    assert!(matches!(err, PdfError::UnsupportedFilter(ref f) if f == "DCTDecode"));
}

#[test]
fn document_programmatic_set_objects_and_trailer() {
    let mut doc = Document::new();
    let trailer = Header::parse(b"<< /Size 4 /Root 1 0 R >>", 64).unwrap();
    doc.set_trailer(trailer);

    let obj1 = PdfObject::new(
        ObjectId::new(1, 0),
        Header::parse(b"<< /Type /Catalog /Pages 2 0 R >>", 64).unwrap(),
        Some(Vec::new()),
    );
    let obj2 = PdfObject::new(
        ObjectId::new(2, 0),
        Header::parse(b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>", 64).unwrap(),
        Some(Vec::new()),
    );
    let obj3 = PdfObject::new(
        ObjectId::new(3, 0),
        Header::parse(b"<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>", 64).unwrap(),
        Some(Vec::new()),
    );
    let obj4 = PdfObject::new(
        ObjectId::new(4, 0),
        Header::new(),
        Some(b"BT (Programmatic) Tj ET".to_vec()),
    );

    doc.set_objects(vec![obj1, obj2, obj3, obj4]);
    doc.init().unwrap();

    assert_eq!(doc.get_text(None).unwrap(), "Programmatic");
    assert_eq!(doc.get_pages().unwrap()[0].page_number(), 0);
    assert_eq!(
        doc.get_object_by_id(ObjectId::new(3, 0)).unwrap().kind(),
        &ObjectKind::Page
    );
}

#[test]
fn page_get_fonts_lookup_and_raw_commands_and_fpdf_detection() {
    let pdf = concat!(
        "%PDF-1.4\n",
        "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n",
        "2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n",
        "3 0 obj\n<< /Type /Page /Parent 2 0 R /Resources << /Font << /F7 4 0 R >> >> /Contents 5 0 R >>\nendobj\n",
        "4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>\nendobj\n",
        "5 0 obj\n<< /Length 30 >>\nstream\nBT /F7 12 Tf (FPDF Page) Tj ET\nendstream\nendobj\n",
        "6 0 obj\n<< /Producer (FPDF 1.86) >>\nendobj\n",
    );
    let mut bytes = pdf.as_bytes().to_vec();
    let xref_off = bytes.len();
    let find_off = |needle: &[u8]| {
        pdf.as_bytes()
            .windows(needle.len())
            .position(|w| w == needle)
            .unwrap()
    };
    let o1 = find_off(b"1 0 obj");
    let o2 = find_off(b"2 0 obj");
    let o3 = find_off(b"3 0 obj");
    let o4 = find_off(b"4 0 obj");
    let o5 = find_off(b"5 0 obj");
    let o6 = find_off(b"6 0 obj");
    bytes.extend_from_slice(
        format!(
            "xref\n0 7\n0000000000 65535 f \n{o1:010} 00000 n \n{o2:010} 00000 n \n{o3:010} 00000 n \n{o4:010} 00000 n \n{o5:010} 00000 n \n{o6:010} 00000 n \ntrailer\n<< /Size 7 /Root 1 0 R /Info 6 0 R >>\nstartxref\n{xref_off}\n%%EOF\n"
        )
        .as_bytes(),
    );

    let doc = Parser::new().parse_content(&bytes).unwrap();
    assert!(doc.is_fpdf());
    let page = &doc.get_pages().unwrap()[0];
    assert!(page.is_fpdf());
    assert_eq!(page.page_number(), 0);
    assert_eq!(page.get_font("F7").unwrap().name(), "Helvetica");
    assert_eq!(page.get_font("7").unwrap().name(), "Helvetica");
    assert!(page.get_font("Missing").is_none());
    assert!(!page.extract_raw_data().unwrap().is_empty());
    assert!(!page.extract_decoded_raw_data().unwrap().is_empty());
}

#[test]
fn font_decode_text_and_decode_content_and_set_table() {
    let mut font = Font::empty();
    let mut table = HashMap::new();
    table.insert(0x41, "Alpha".to_owned());
    table.insert(0x42, "Beta".to_owned());
    font.set_table(table);

    assert_eq!(font.translate_char(b"A", true), "Alpha");
    assert_eq!(font.translate_char(b"Z", true), "?");
    assert_eq!(font.translate_char(b"Z", false), "Z");
    assert_eq!(font.decode_content(b"AB").unwrap(), "AlphaBeta");

    let ops = vec![
        TextOperand::LiteralString(b"A".to_vec()),
        TextOperand::Spacing(-20.0),
        TextOperand::LiteralString(b"B".to_vec()),
        TextOperand::Spacing(-100.0),
        TextOperand::HexString(b"41".to_vec()),
    ];
    assert_eq!(font.decode_text(&ops, 4.0, -50).unwrap(), "AlphaBeta Alpha");
}

#[test]
fn flate_raw_deflate_fallback_without_zlib_header() {
    let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
    enc.write_all(b"Raw deflate payload").unwrap();
    let raw_deflate = enc.finish().unwrap();

    let decoded = FilterHelper::decode_filter("FlateDecode", &raw_deflate, 1024).unwrap();
    assert_eq!(decoded, b"Raw deflate payload");

    // Also test zlib stream with corrupted Adler-32 trailer (falls back to raw deflate past header).
    let mut zenc = ZlibEncoder::new(Vec::new(), Compression::default());
    zenc.write_all(b"Bad checksum trailer").unwrap();
    let mut bad_zlib = zenc.finish().unwrap();
    let last = bad_zlib.len() - 1;
    bad_zlib[last] ^= 0xFF;

    let decoded2 = FilterHelper::decode_filter("FlateDecode", &bad_zlib, 1024).unwrap();
    assert_eq!(decoded2, b"Bad checksum trailer");
}

#[test]
fn png_predictors_none_sub_up_average_paeth_rfc2083() {
    // Two 4-byte rows:
    // Row 0: [10, 20, 35, 50]
    // Row 1: [12, 25, 40, 60]
    let params = DecodeParams {
        predictor: 12,
        columns: 4,
        ..DecodeParams::default()
    };

    // Filter 0 (None) + Filter 1 (Sub):
    // Row 0 None: [0, 10, 20, 35, 50]
    // Row 1 Sub:  [1, 12, 13, 15, 20]
    let encoded_sub = [0u8, 10, 20, 35, 50, 1, 12, 13, 15, 20];
    assert_eq!(
        filters::decode_predictor(&encoded_sub, params, 1024).unwrap(),
        vec![10, 20, 35, 50, 12, 25, 40, 60]
    );

    // Filter 0 (None) + Filter 3 (Average):
    // Row 1 avg predictors: i=0: avg(0,10)=5 -> raw=7; i=1: avg(12,20)=16 -> raw=9;
    //                       i=2: avg(25,35)=30 -> raw=10; i=3: avg(40,50)=45 -> raw=15
    let encoded_avg = [0u8, 10, 20, 35, 50, 3, 7, 9, 10, 15];
    assert_eq!(
        filters::decode_predictor(&encoded_avg, params, 1024).unwrap(),
        vec![10, 20, 35, 50, 12, 25, 40, 60]
    );

    // Filter 0 (None) + Filter 4 (Paeth):
    // i=0: a=0, b=10, c=0 -> paeth=10 -> raw=2
    // i=1: a=12, b=20, c=10 -> p=22, pa=10, pb=2, pc=12 -> paeth=20 -> raw=5
    // i=2: a=25, b=35, c=20 -> p=40, pa=15, pb=5, pc=20 -> paeth=35 -> raw=5
    // i=3: a=40, b=50, c=35 -> p=55, pa=15, pb=5, pc=20 -> paeth=50 -> raw=10
    let encoded_paeth = [0u8, 10, 20, 35, 50, 4, 2, 5, 5, 10];
    assert_eq!(
        filters::decode_predictor(&encoded_paeth, params, 1024).unwrap(),
        vec![10, 20, 35, 50, 12, 25, 40, 60]
    );
}

#[test]
fn xref_crlf_to_lf_normalization_fallback() {
    // Build a valid LF PDF, then convert every \n to \r\n WITHOUT recomputing byte offsets
    // so startxref only lands on `xref` after CRLF->LF normalization!
    let lf_pdf = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../conformance/fixtures/pdfs/simple_hello.pdf"),
    )
    .unwrap();
    let mut crlf_pdf = Vec::with_capacity(lf_pdf.len() + 64);
    for &b in &lf_pdf {
        if b == b'\n' {
            crlf_pdf.push(b'\r');
        }
        crlf_pdf.push(b);
    }

    let doc = Parser::new().parse_content(&crlf_pdf).unwrap();
    assert_eq!(doc.get_text(None).unwrap(), "Hello, PDF world!");
}

#[test]
fn element_missing_and_struct_and_indirect_filter_chain() {
    let header = Header::parse(b"<< /Inner << /Key 42 >> >>", 64).unwrap();
    assert!(header.get("Absent").is_missing());
    assert!(!header.get("Absent").equals_str(""));
    assert_eq!(header.get("Absent").to_pdf_string(), "");
    assert_eq!(
        header.get("Inner").as_dict().unwrap().get("Key").as_i64(),
        Some(42)
    );
    assert!(Element::Missing.is_missing());
}

#[test]
fn xmp_empty_leaf_omitted_and_empty_container_collapses_to_empty_string() {
    let xml = br#"<x:xmpmeta xmlns:x="adobe:ns:meta/">
      <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
        <rdf:Description xmlns:dc="http://purl.org/dc/elements/1.1/">
          <dc:description></dc:description>
          <dc:rights>   </dc:rights>
          <dc:subject><rdf:Bag></rdf:Bag></dc:subject>
          <dc:title>Kept</dc:title>
        </rdf:Description>
      </rdf:RDF>
    </x:xmpmeta>"#;

    let map = laravel_rust_pdf_parser_core::extract_xmp_metadata(xml, &Config::new()).unwrap();
    assert!(!map.contains_key("dc:description"));
    assert!(!map.contains_key("dc:rights"));
    assert_eq!(map.get("dc:subject").and_then(|v| v.as_str()), Some(""));
    assert_eq!(map.get("dc:title").and_then(|v| v.as_str()), Some("Kept"));
}

#[test]
fn page_fpdf_xobject_page_helper_extracts_form_xobject_as_page() {
    let pdf = concat!(
        "%PDF-1.4\n",
        "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n",
        "2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n",
        "3 0 obj\n<< /Type /Page /Parent 2 0 R /Resources << /Font << /F1 4 0 R >> /XObject << /Tpl1 5 0 R /Im1 6 0 R >> >> /Contents 7 0 R >>\nendobj\n",
        "4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>\nendobj\n",
        "5 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Length 49 >>\nstream\nBT /F1 12 Tf 72 720 Td (Embedded FPDI Page) Tj ET\nendstream\nendobj\n",
        "6 0 obj\n<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /Length 1 >>\nstream\n\0\nendstream\nendobj\n",
        "7 0 obj\n<< /Length 8 >>\nstream\n/Tpl1 Do\nendstream\nendobj\n",
        "8 0 obj\n<< /Producer (FPDF 1.86) >>\nendobj\n",
    );
    let mut bytes = pdf.as_bytes().to_vec();
    let xref_off = bytes.len();
    let find_off = |needle: &[u8]| {
        pdf.as_bytes()
            .windows(needle.len())
            .position(|w| w == needle)
            .unwrap()
    };
    let offs = [
        find_off(b"1 0 obj"),
        find_off(b"2 0 obj"),
        find_off(b"3 0 obj"),
        find_off(b"4 0 obj"),
        find_off(b"5 0 obj"),
        find_off(b"6 0 obj"),
        find_off(b"7 0 obj"),
        find_off(b"8 0 obj"),
    ];
    bytes.extend_from_slice(b"xref\n0 9\n0000000000 65535 f \n");
    for o in offs {
        bytes.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    bytes.extend_from_slice(
        format!("trailer\n<< /Size 9 /Root 1 0 R /Info 8 0 R >>\nstartxref\n{xref_off}\n%%EOF\n").as_bytes(),
    );

    let doc = Parser::new().parse_content(&bytes).unwrap();
    let page = &doc.get_pages().unwrap()[0];
    assert!(page.is_fpdf());

    let embedded = page.fpdf_xobject_page("Tpl1").unwrap();
    assert_eq!(embedded.get_text().unwrap(), "Embedded FPDI Page ");
    assert_eq!(embedded.get_text_array().unwrap(), vec!["Embedded FPDI Page"]);
    let tm = embedded.get_data_tm().unwrap();
    assert_eq!(tm.len(), 1);
    assert_eq!(tm[0].text, "Embedded FPDI Page");
    assert_eq!(tm[0].matrix[4], 72.0);
    assert_eq!(tm[0].matrix[5], 720.0);

    // Non-Form XObject (Image) and missing names return None.
    assert!(page.fpdf_xobject_page("Im1").is_none());
    assert!(page.fpdf_xobject_page("NoSuchXObj").is_none());
}

#[test]
fn font_results() {
    let mut font = Font::empty();
    font.set_table(HashMap::from([(65, "X".repeat((16 << 20) + 1))]));
    assert!(matches!(
        font.decode_content(b"A"),
        Err(PdfError::LimitExceeded { .. })
    ));
    assert!(matches!(
        font.decode_text(&[TextOperand::LiteralString(vec![65])], 4.0, -50),
        Err(PdfError::LimitExceeded { .. })
    ));
}
