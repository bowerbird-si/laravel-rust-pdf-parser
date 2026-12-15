//! Quick start: the README shows this program, and CI builds and runs it.

use laravel_rust_pdf_parser::{Config, MetadataValue, Parser};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let pdf = sample_pdf();
    let parser = Parser::with_config(Config::new().with_retain_image_content(false));
    let document = parser.parse_content(&pdf)?;

    let text = document.get_text(None)?;
    let details = document.get_details();

    println!("Text: {text}");
    if let Some(MetadataValue::String(title)) = details.get("Title") {
        println!("Title: {title}");
    }
    if let Some(MetadataValue::Integer(pages)) = details.get("Pages") {
        println!("Pages: {pages}");
    }
    Ok(())
}

fn sample_pdf() -> Vec<u8> {
    let objects = [
        (1u32, "<< /Type /Catalog /Pages 2 0 R >>"),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        (
            3,
            "<< /Type /Page /Parent 2 0 R /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>",
        ),
        (
            4,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        ),
        (
            5,
            "<< /Length 48 >>\nstream\nBT /F1 12 Tf 72 720 Td (Hello, PDF world!) Tj ET\nendstream",
        ),
        (6, "<< /Title (Quick Start Sample) >>"),
    ];

    let mut out = Vec::from(&b"%PDF-1.4\n"[..]);
    let mut offsets = Vec::new();
    for (num, body) in objects {
        offsets.push(out.len());
        out.extend_from_slice(format!("{num} 0 obj\n{body}\nendobj\n").as_bytes());
    }
    let xref_offset = out.len();
    out.extend_from_slice(b"xref\n0 7\n0000000000 65535 f \n");
    for off in offsets {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size 7 /Root 1 0 R /Info 6 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n")
            .as_bytes(),
    );
    out
}
