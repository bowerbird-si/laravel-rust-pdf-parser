//! PDF character encodings and PostScript glyph-name lookup derived from ISO 32000-1:2008
//! Annex D (Tables D.1–D.2 and D.4), ISO/IEC 8859-1, and ISO/IEC 8859-15.
//!
//! PHP equivalents: `Smalot\PdfParser\Encoding`, `Smalot\PdfParser\Encoding\PDFDocEncoding`.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, OnceLock};
type Table = [Option<u32>; 256];
#[derive(Debug)]
struct GlyphTable {
    codes: Table,
    sequences: BTreeMap<usize, String>,
}
type LazyTable = Arc<OnceLock<Box<GlyphTable>>>;

// Short composite glyph names such as f_f_i represent several letters.
fn glyph_sequence(name: &str) -> Option<String> {
    let base = name.split('.').next()?;
    ((3..=7).contains(&base.len())
        && base.len() % 2 == 1
        && base.bytes().enumerate().all(|(i, b)| {
            if i % 2 == 0 {
                b.is_ascii_alphabetic()
            } else {
                b == b'_'
            }
        }))
    .then(|| base.replace('_', ""))
}
pub(crate) type Differences = Arc<[Element]>;

use crate::element::{Element, Header, MetadataValue};
use crate::error::PdfError;

/// Provenance: ISO 32000-1:2008 Annex D Table D.2 (PDFDocEncoding), public specification.
const PDF_DOC_HIGH: [Option<char>; 128] = [
    // 0x80..=0x8F
    Some('\u{2022}'),
    Some('\u{2020}'),
    Some('\u{2021}'),
    Some('\u{2026}'),
    Some('\u{2014}'),
    Some('\u{2013}'),
    Some('\u{0192}'),
    Some('\u{2044}'),
    Some('\u{2039}'),
    Some('\u{203A}'),
    Some('\u{2212}'),
    Some('\u{2030}'),
    Some('\u{201E}'),
    Some('\u{201C}'),
    Some('\u{201D}'),
    Some('\u{2018}'),
    // 0x90..=0x9F
    Some('\u{2019}'),
    Some('\u{201A}'),
    Some('\u{2122}'),
    Some('\u{FB01}'),
    Some('\u{FB02}'),
    Some('\u{0141}'),
    Some('\u{0152}'),
    Some('\u{0160}'),
    Some('\u{0178}'),
    Some('\u{017D}'),
    Some('\u{0131}'),
    Some('\u{0142}'),
    Some('\u{0153}'),
    Some('\u{0161}'),
    Some('\u{017E}'),
    None,
    // 0xA0..=0xAF (0xA0 = Euro, 0xAD = undefined)
    Some('\u{20AC}'),
    Some('\u{00A1}'),
    Some('\u{00A2}'),
    Some('\u{00A3}'),
    Some('\u{00A4}'),
    Some('\u{00A5}'),
    Some('\u{00A6}'),
    Some('\u{00A7}'),
    Some('\u{00A8}'),
    Some('\u{00A9}'),
    Some('\u{00AA}'),
    Some('\u{00AB}'),
    Some('\u{00AC}'),
    None,
    Some('\u{00AE}'),
    Some('\u{00AF}'),
    // 0xB0..=0xBF
    Some('\u{00B0}'),
    Some('\u{00B1}'),
    Some('\u{00B2}'),
    Some('\u{00B3}'),
    Some('\u{00B4}'),
    Some('\u{00B5}'),
    Some('\u{00B6}'),
    Some('\u{00B7}'),
    Some('\u{00B8}'),
    Some('\u{00B9}'),
    Some('\u{00BA}'),
    Some('\u{00BB}'),
    Some('\u{00BC}'),
    Some('\u{00BD}'),
    Some('\u{00BE}'),
    Some('\u{00BF}'),
    // 0xC0..=0xCF
    Some('\u{00C0}'),
    Some('\u{00C1}'),
    Some('\u{00C2}'),
    Some('\u{00C3}'),
    Some('\u{00C4}'),
    Some('\u{00C5}'),
    Some('\u{00C6}'),
    Some('\u{00C7}'),
    Some('\u{00C8}'),
    Some('\u{00C9}'),
    Some('\u{00CA}'),
    Some('\u{00CB}'),
    Some('\u{00CC}'),
    Some('\u{00CD}'),
    Some('\u{00CE}'),
    Some('\u{00CF}'),
    // 0xD0..=0xDF
    Some('\u{00D0}'),
    Some('\u{00D1}'),
    Some('\u{00D2}'),
    Some('\u{00D3}'),
    Some('\u{00D4}'),
    Some('\u{00D5}'),
    Some('\u{00D6}'),
    Some('\u{00D7}'),
    Some('\u{00D8}'),
    Some('\u{00D9}'),
    Some('\u{00DA}'),
    Some('\u{00DB}'),
    Some('\u{00DC}'),
    Some('\u{00DD}'),
    Some('\u{00DE}'),
    Some('\u{00DF}'),
    // 0xE0..=0xEF
    Some('\u{00E0}'),
    Some('\u{00E1}'),
    Some('\u{00E2}'),
    Some('\u{00E3}'),
    Some('\u{00E4}'),
    Some('\u{00E5}'),
    Some('\u{00E6}'),
    Some('\u{00E7}'),
    Some('\u{00E8}'),
    Some('\u{00E9}'),
    Some('\u{00EA}'),
    Some('\u{00EB}'),
    Some('\u{00EC}'),
    Some('\u{00ED}'),
    Some('\u{00EE}'),
    Some('\u{00EF}'),
    // 0xF0..=0xFF
    Some('\u{00F0}'),
    Some('\u{00F1}'),
    Some('\u{00F2}'),
    Some('\u{00F3}'),
    Some('\u{00F4}'),
    Some('\u{00F5}'),
    Some('\u{00F6}'),
    Some('\u{00F7}'),
    Some('\u{00F8}'),
    Some('\u{00F9}'),
    Some('\u{00FA}'),
    Some('\u{00FB}'),
    Some('\u{00FC}'),
    Some('\u{00FD}'),
    Some('\u{00FE}'),
    Some('\u{00FF}'),
];

/// Provenance: ISO 32000-1:2008 Annex D Table D.1 (WinAnsiEncoding / CP1252), 0x80..=0x9F.
const WIN_ANSI_80_9F: [char; 32] = [
    '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}', '\u{017D}', '\u{008F}',
    '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
];

/// Provenance: ISO 32000-1:2008 Annex D Table D.1 (MacRomanEncoding), 0x80..=0xFF.
const MAC_ROMAN_HIGH: [char; 128] = [
    // 0x80..=0x8F
    '\u{00C4}', '\u{00C5}', '\u{00C7}', '\u{00C9}', '\u{00D1}', '\u{00D6}', '\u{00DC}', '\u{00E1}',
    '\u{00E0}', '\u{00E2}', '\u{00E4}', '\u{00E3}', '\u{00E5}', '\u{00E7}', '\u{00E9}', '\u{00E8}',
    // 0x90..=0x9F
    '\u{00EA}', '\u{00EB}', '\u{00ED}', '\u{00EC}', '\u{00EE}', '\u{00EF}', '\u{00F1}', '\u{00F3}',
    '\u{00F2}', '\u{00F4}', '\u{00F6}', '\u{00F5}', '\u{00FA}', '\u{00F9}', '\u{00FB}', '\u{00FC}',
    // 0xA0..=0xAF
    '\u{2020}', '\u{00B0}', '\u{00A2}', '\u{00A3}', '\u{00A7}', '\u{2022}', '\u{00B6}', '\u{00DF}',
    '\u{00AE}', '\u{00A9}', '\u{2122}', '\u{00B4}', '\u{00A8}', '\u{2260}', '\u{00C6}', '\u{00D8}',
    // 0xB0..=0xBF
    '\u{221E}', '\u{00B1}', '\u{2264}', '\u{2265}', '\u{00A5}', '\u{00B5}', '\u{2202}', '\u{2211}',
    '\u{220F}', '\u{03C0}', '\u{222B}', '\u{00AA}', '\u{00BA}', '\u{03A9}', '\u{00E6}', '\u{00F8}',
    // 0xC0..=0xCF
    '\u{00BF}', '\u{00A1}', '\u{00AC}', '\u{221A}', '\u{0192}', '\u{2248}', '\u{2206}', '\u{00AB}',
    '\u{00BB}', '\u{2026}', '\u{00A0}', '\u{00C0}', '\u{00C3}', '\u{00D5}', '\u{0152}', '\u{0153}',
    // 0xD0..=0xDF
    '\u{2013}', '\u{2014}', '\u{201C}', '\u{201D}', '\u{2018}', '\u{2019}', '\u{00F7}', '\u{25CA}',
    '\u{00FF}', '\u{0178}', '\u{2044}', '\u{20AC}', '\u{2039}', '\u{203A}', '\u{FB01}', '\u{FB02}',
    // 0xE0..=0xEF
    '\u{2021}', '\u{00B7}', '\u{201A}', '\u{201E}', '\u{2030}', '\u{00C2}', '\u{00CA}', '\u{00C1}',
    '\u{00CB}', '\u{00C8}', '\u{00CD}', '\u{00CE}', '\u{00CF}', '\u{00CC}', '\u{00D3}', '\u{00D4}',
    // 0xF0..=0xFF
    '\u{F8FF}', '\u{00D2}', '\u{00DA}', '\u{00DB}', '\u{00D9}', '\u{0131}', '\u{02C6}', '\u{02DC}',
    '\u{00AF}', '\u{02D8}', '\u{02D9}', '\u{02DA}', '\u{00B8}', '\u{02DD}', '\u{02DB}', '\u{02C7}',
];

/// Converts a `PDFDocEncoding` byte slice to UTF-8 per ISO 32000-1 Annex D Table D.2.
///
/// PHP equivalent: `PDFDocEncoding::convertPDFDoc2UTF8(string $content)`.
///
/// ```
/// use laravel_rust_pdf_parser_core::convert_pdf_doc_to_utf8;
///
/// assert_eq!(convert_pdf_doc_to_utf8(&[0xA0, 0x93, 0xE9]), "\u{20AC}\u{FB01}\u{00E9}");
/// ```
#[must_use]
pub fn convert_pdf_doc_to_utf8(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        match b {
            0x18 => out.push('\u{02D8}'),
            0x19 => out.push('\u{02C7}'),
            0x1A => out.push('\u{02C6}'),
            0x1B => out.push('\u{02D9}'),
            0x1C => out.push('\u{02DD}'),
            0x1D => out.push('\u{02DB}'),
            0x1E => out.push('\u{02DA}'),
            0x1F => out.push('\u{02DC}'),
            0x7F => {}
            0x00..=0x17 | 0x20..=0x7E => out.push(char::from(b)),
            0x80..=0xFF => {
                if let Some(ch) = PDF_DOC_HIGH[usize::from(b - 0x80)] {
                    out.push(ch);
                }
            }
        }
    }
    out
}

/// Converts a `WinAnsiEncoding` (Windows-1252) byte slice to UTF-8.
#[must_use]
pub fn decode_win_ansi(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        out.push(win_ansi_byte(b));
    }
    out
}

/// Maps a single `WinAnsiEncoding` byte to a Unicode scalar value.
#[must_use]
pub const fn win_ansi_byte(b: u8) -> char {
    match b {
        0x80..=0x9F => WIN_ANSI_80_9F[(b - 0x80) as usize],
        _ => b as char,
    }
}

/// Converts a `MacRomanEncoding` byte slice to UTF-8.
#[must_use]
pub fn decode_mac_roman(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        out.push(mac_roman_byte(b));
    }
    out
}

/// Maps a single `MacRomanEncoding` byte to a Unicode scalar value.
#[must_use]
pub const fn mac_roman_byte(b: u8) -> char {
    if b < 0x80 {
        b as char
    } else {
        MAC_ROMAN_HIGH[(b - 0x80) as usize]
    }
}

/// Converts an `ISOLatin1Encoding` (ISO/IEC 8859-1) byte slice to UTF-8.
#[must_use]
pub fn decode_iso_latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

/// Converts an `ISOLatin9Encoding` (ISO/IEC 8859-15) byte slice to UTF-8.
#[must_use]
pub fn decode_iso_latin9(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| iso_latin9_byte(b)).collect()
}

/// Maps a single `ISOLatin9Encoding` (ISO/IEC 8859-15) byte to a Unicode scalar value.
#[must_use]
pub const fn iso_latin9_byte(b: u8) -> char {
    match b {
        0xA4 => '\u{20AC}',
        0xA6 => '\u{0160}',
        0xA8 => '\u{0161}',
        0xB4 => '\u{017D}',
        0xB8 => '\u{017E}',
        0xBC => '\u{0152}',
        0xBD => '\u{0153}',
        0xBE => '\u{0178}',
        _ => b as char,
    }
}

/// Maps a single `StandardEncoding` byte per ISO 32000-1 Annex D Table D.1.
#[must_use]
pub const fn standard_encoding_byte(b: u8) -> char {
    match b {
        0x27 => '\u{2019}', // quoteright
        0x60 => '\u{2018}', // quoteleft
        0xA1 => '\u{00A1}',
        0xA2 => '\u{00A2}',
        0xA3 => '\u{00A3}',
        0xA4 => '\u{2044}', // fraction
        0xA5 => '\u{00A5}',
        0xA6 => '\u{0192}', // florin
        0xA7 => '\u{00A7}',
        0xA8 => '\u{00A4}', // currency
        0xA9 => '\u{0027}', // quotesingle
        0xAA => '\u{201C}', // quotedblleft
        0xAB => '\u{00AB}',
        0xAC => '\u{2039}',
        0xAD => '\u{203A}',
        0xAE => '\u{FB01}', // fi
        0xAF => '\u{FB02}', // fl
        0xB1 => '\u{2013}', // endash
        0xB2 => '\u{2020}', // dagger
        0xB3 => '\u{2021}', // daggerdbl
        0xB4 => '\u{00B7}', // periodcentered
        0xB6 => '\u{00B6}', // paragraph
        0xB7 => '\u{2022}', // bullet
        0xB8 => '\u{201A}', // quotesinglbase
        0xB9 => '\u{201E}', // quotedblbase
        0xBA => '\u{201D}', // quotedblright
        0xBB => '\u{00BB}',
        0xBC => '\u{2026}', // ellipsis
        0xBD => '\u{2030}', // perthousand
        0xBF => '\u{00BF}',
        0xC1 => '\u{0060}', // grave
        0xC2 => '\u{00B4}', // acute
        0xC3 => '\u{02C6}', // circumflex
        0xC4 => '\u{02DC}', // tilde
        0xC5 => '\u{00AF}', // macron
        0xC6 => '\u{02D8}', // breve
        0xC7 => '\u{02D9}', // dotaccent
        0xC8 => '\u{00A8}', // dieresis
        0xCA => '\u{02DA}', // ring
        0xCB => '\u{00B8}', // cedilla
        0xCD => '\u{02DD}', // hungarumlaut
        0xCE => '\u{02DB}', // ogonek
        0xCF => '\u{02C7}', // caron
        0xD0 => '\u{2014}', // emdash
        0xE1 => '\u{00C6}', // AE
        0xE3 => '\u{00AA}', // ordfeminine
        0xE8 => '\u{0141}', // Lslash
        0xE9 => '\u{00D8}', // Oslash
        0xEA => '\u{0152}', // OE
        0xEB => '\u{00BA}', // ordmasculine
        0xF1 => '\u{00E6}', // ae
        0xF5 => '\u{0131}', // dotlessi
        0xF8 => '\u{0142}', // lslash
        0xF9 => '\u{00F8}', // oslash
        0xFA => '\u{0153}', // oe
        0xFB => '\u{00DF}', // germandbls
        _ => b as char,
    }
}

/// Decodes a named single-byte PDF encoding (`WinAnsiEncoding`, `MacRomanEncoding`,
/// `StandardEncoding`, `ISOLatin1Encoding`, `ISOLatin9Encoding`, `PDFDocEncoding`).
#[must_use]
pub fn decode_named_encoding(name: &str, bytes: &[u8]) -> Option<String> {
    match name {
        "WinAnsiEncoding" | "Ansi" => Some(decode_win_ansi(bytes)),
        "MacRomanEncoding" => Some(decode_mac_roman(bytes)),
        "StandardEncoding" => {
            // Note: StandardEncoding for ASCII matches Latin-1/ASCII; for non-ASCII uses Annex D.
            Some(
                bytes
                    .iter()
                    .map(|&b| {
                        if b < 0x80 && b != 0x27 && b != 0x60 {
                            char::from(b)
                        } else if b == 0x27 {
                            '\''
                        } else if b == 0x60 {
                            '`'
                        } else {
                            standard_encoding_byte(b)
                        }
                    })
                    .collect(),
            )
        }
        "ISOLatin1Encoding" => Some(decode_iso_latin1(bytes)),
        "ISOLatin9Encoding" => Some(decode_iso_latin9(bytes)),
        "PDFDocEncoding" => Some(convert_pdf_doc_to_utf8(bytes)),
        _ => None,
    }
}

/// Resolves a PostScript glyph name (ISO 32000-1 Annex D Latin character set + algorithmic
/// `uniXXXX` / `uXXXXX`) to a Unicode code point.
#[must_use]
pub fn glyph_name_to_unicode(name: &str) -> Option<u32> {
    // Strip suffix after `.` (e.g. `A.sc`, `fi.alt`) per Adobe Glyph List specification.
    let base = name.split('.').next().unwrap_or(name);
    if base.is_empty() {
        return None;
    }

    // Algorithmic `uniXXXX` (4 hex digits) and `uXXXX`..`uXXXXXX`.
    if let Some(hex) = base.strip_prefix("uni")
        && hex.len() == 4
        && let Ok(cp) = u32::from_str_radix(hex, 16)
        && char::from_u32(cp).is_some()
    {
        return Some(cp);
    }
    if let Some(hex) = base.strip_prefix('u')
        && (4..=6).contains(&hex.len())
        && hex
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_lowercase())
        && let Ok(cp) = u32::from_str_radix(hex, 16)
        && char::from_u32(cp).is_some()
    {
        return Some(cp);
    }

    // Single ASCII letter/digit shortcut.
    if base.len() == 1 {
        let b = base.as_bytes()[0];
        if b.is_ascii_alphanumeric() {
            return Some(u32::from(b));
        }
    }

    // Binary search over ISO 32000-1 Annex D Latin glyph table (sorted by name).
    ANNEX_D_GLYPHS
        .binary_search_by_key(&base, |&(k, _)| k)
        .ok()
        .map(|idx| ANNEX_D_GLYPHS[idx].1)
}

/// PDF font encoding dictionary with `/BaseEncoding` and `/Differences` glyph-name overrides.
///
/// PHP equivalent: `Smalot\PdfParser\Encoding`.
///
/// ```
/// use laravel_rust_pdf_parser_core::{Encoding, Header};
///
/// let header = Header::parse(
///     b"<< /Type /Encoding /BaseEncoding /WinAnsiEncoding /Differences [65 /Aacute /Euro] >>",
///     64,
/// ).unwrap();
/// let enc = Encoding::from_header(&header).unwrap();
/// assert_eq!(enc.translate_char(65), Some(0x00C1));
/// assert_eq!(enc.translate_char(66), Some(0x20AC));
/// ```
#[derive(Clone, Debug)]
pub struct Encoding {
    base_encoding: String,
    differences: Option<Differences>,
    base: Base,
    encoded_space: bool,
    table: LazyTable,
}

impl PartialEq for Encoding {
    fn eq(&self, other: &Self) -> bool {
        self.base == other.base
            && self.encoded_space == other.encoded_space
            && self.base_encoding == other.base_encoding
            && self.differences == other.differences
    }
}

impl Encoding {
    /// Builds an [`Encoding`] from a PDF encoding dictionary header.
    ///
    /// Returns [`PdfError::EncodingNotFound`] if `/BaseEncoding` specifies an unknown encoding.
    pub fn from_header(header: &Header) -> Result<Self, PdfError> {
        Self::with_differences(
            header,
            header
                .get("Differences")
                .as_array()
                .map(|items| Self::differences(items.iter())),
        )
    }

    pub(crate) fn differences<'a>(items: impl Iterator<Item = &'a Element>) -> Differences {
        items
            .filter(|v| matches!(v, Element::Name(_) | Element::Numeric(_)))
            .cloned()
            .collect()
    }

    pub(crate) fn with_differences(
        header: &Header,
        differences: Option<Differences>,
    ) -> Result<Self, PdfError> {
        let raw = header.get("BaseEncoding").as_name().unwrap_or("");
        let base = match raw {
            "" | "StandardEncoding" => Base::Standard,
            "WinAnsiEncoding" | "Ansi" => Base::Ansi,
            "MacRomanEncoding" => Base::MacRoman,
            "ISOLatin1Encoding" => Base::Latin1,
            "ISOLatin9Encoding" => Base::Latin9,
            "PDFDocEncoding" => Base::PdfDoc,
            other => return Err(PdfError::EncodingNotFound(other.to_owned())),
        };
        static BASES: [OnceLock<LazyTable>; 6] = [const { OnceLock::new() }; 6];
        let table = if differences.as_ref().is_none_or(|d| d.is_empty()) {
            BASES[base as usize].get_or_init(LazyTable::default).clone()
        } else {
            LazyTable::default()
        };
        Ok(Self {
            base_encoding: if raw.is_empty() { "Ansi" } else { raw }.to_owned(),
            base,
            encoded_space: false,
            differences,
            table,
        })
    }

    pub(crate) fn indirect(mut self) -> Self {
        self.encoded_space =
            self.base_encoding != "Ansi" && self.differences.as_ref().is_some_and(|d| !d.is_empty());
        self
    }

    fn mapping(&self) -> &GlyphTable {
        self.table.get_or_init(|| {
            let mut table = Box::new(GlyphTable {
                codes: self.base.table(),
                sequences: BTreeMap::new(),
            });
            let mut code = 0usize;
            for item in self.differences.iter().flat_map(|d| d.iter()) {
                match item {
                    Element::Numeric(n) if n.is_finite() && *n >= 0.0 => {
                        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                        {
                            code = *n as usize;
                        }
                    }
                    Element::Name(glyph) => {
                        if code < 256 {
                            table.codes[code] = glyph_name_to_unicode(glyph);
                            table.sequences.remove(&code);
                            if let Some(text) = glyph_sequence(glyph) {
                                table.sequences.insert(code, text);
                            }
                        }
                        code = code.saturating_add(1);
                    }
                    _ => {}
                }
            }
            // In indirect encoding dictionaries PHP resolves the space glyph to NBSP.
            if self.encoded_space {
                for cp in &mut table.codes {
                    if *cp == Some(32) {
                        *cp = Some(0xa0);
                    }
                }
            }
            table
        })
    }

    /// Returns the `/BaseEncoding` name (defaulting to `"Ansi"` when omitted).
    #[must_use]
    pub fn base_encoding(&self) -> &str {
        &self.base_encoding
    }

    /// Translates a single byte code into its Unicode code point.
    ///
    /// PHP equivalent: `Encoding::translateChar(int $dec)`.
    #[must_use]
    pub fn translate_char(&self, code: u8) -> Option<u32> {
        self.mapping().codes[usize::from(code)]
    }

    /// Decodes a byte slice through this encoding dictionary to UTF-8.
    #[must_use]
    pub fn decode_bytes(&self, bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len());
        let table = self.mapping();
        for &b in bytes {
            if let Some(cp) = table.codes[usize::from(b)]
                && let Some(ch) = char::from_u32(cp)
            {
                out.push(ch);
            } else if let Some(seq) = table.sequences.get(&usize::from(b)) {
                out.push_str(seq);
            } else {
                out.push(char::from(b));
            }
        }
        out
    }

    /// Returns the encoding dictionary details (`BaseEncoding`, optional `Differences`, `Type`).
    ///
    /// PHP equivalent: `Encoding::getDetails(bool $deep = true)`.
    #[must_use]
    pub fn details(&self) -> BTreeMap<String, MetadataValue> {
        let mut out = BTreeMap::new();
        out.insert(
            "BaseEncoding".to_owned(),
            MetadataValue::String(self.base_encoding.clone()),
        );
        if let Some(ref diff) = self.differences {
            out.insert(
                "Differences".to_owned(),
                MetadataValue::String(Element::Array(diff.to_vec()).to_pdf_string()),
            );
        }
        out.insert("Type".to_owned(), MetadataValue::String("Encoding".to_owned()));
        out
    }
}

impl fmt::Display for Encoding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.base_encoding)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Base {
    Standard,
    Ansi,
    MacRoman,
    Latin1,
    Latin9,
    PdfDoc,
}

impl Base {
    fn table(self) -> Table {
        let mut table = [None; 256];
        for b in 0u8..=255 {
            table[usize::from(b)] = match self {
                Self::Standard => Some(u32::from(standard_encoding_byte(b))),
                Self::Ansi => Some(u32::from(win_ansi_byte(b))),
                Self::MacRoman => Some(u32::from(mac_roman_byte(b))),
                Self::Latin1 => Some(u32::from(b)),
                Self::Latin9 => Some(u32::from(iso_latin9_byte(b))),
                Self::PdfDoc => convert_pdf_doc_to_utf8(&[b]).chars().next().map(u32::from),
            };
        }
        table
    }
}

/// Provenance: ISO 32000-1:2008 Annex D (Tables D.1–D.2 and Symbol, Table D.4),
/// sorted lexicographically for `binary_search_by_key`.
const ANNEX_D_GLYPHS: &[(&str, u32)] = &[
    ("A", 0x0041),
    ("AE", 0x00C6),
    ("Aacute", 0x00C1),
    ("Abreve", 0x0102),
    ("Acircumflex", 0x00C2),
    ("Adieresis", 0x00C4),
    ("Agrave", 0x00C0),
    ("Alpha", 0x0391),
    ("Amacron", 0x0100),
    ("Aogonek", 0x0104),
    ("Aring", 0x00C5),
    ("Atilde", 0x00C3),
    ("B", 0x0042),
    ("Beta", 0x0392),
    ("C", 0x0043),
    ("Cacute", 0x0106),
    ("Ccaron", 0x010C),
    ("Ccedilla", 0x00C7),
    ("Ccircumflex", 0x0108),
    ("Cdotaccent", 0x010A),
    ("Chi", 0x03A7),
    ("D", 0x0044),
    ("Dcaron", 0x010E),
    ("Dcroat", 0x0110),
    ("Delta", 0x2206),
    ("E", 0x0045),
    ("Eacute", 0x00C9),
    ("Ebreve", 0x0114),
    ("Ecaron", 0x011A),
    ("Ecircumflex", 0x00CA),
    ("Edieresis", 0x00CB),
    ("Edotaccent", 0x0116),
    ("Egrave", 0x00C8),
    ("Emacron", 0x0112),
    ("Eng", 0x014A),
    ("Eogonek", 0x0118),
    ("Epsilon", 0x0395),
    ("Eta", 0x0397),
    ("Eth", 0x00D0),
    ("Euro", 0x20AC),
    ("F", 0x0046),
    ("G", 0x0047),
    ("Gamma", 0x0393),
    ("Gbreve", 0x011E),
    ("Gcaron", 0x01E6),
    ("Gcircumflex", 0x011C),
    ("Gcommaaccent", 0x0122),
    ("Gdotaccent", 0x0120),
    ("H", 0x0048),
    ("Hbar", 0x0126),
    ("Hcircumflex", 0x0124),
    ("I", 0x0049),
    ("IJ", 0x0132),
    ("Iacute", 0x00CD),
    ("Ibreve", 0x012C),
    ("Icircumflex", 0x00CE),
    ("Idieresis", 0x00CF),
    ("Idotaccent", 0x0130),
    ("Igrave", 0x00CC),
    ("Imacron", 0x012A),
    ("Iogonek", 0x012E),
    ("Iota", 0x0399),
    ("Itilde", 0x0128),
    ("J", 0x004A),
    ("Jcircumflex", 0x0134),
    ("K", 0x004B),
    ("Kappa", 0x039A),
    ("Kcommaaccent", 0x0136),
    ("L", 0x004C),
    ("Lacute", 0x0139),
    ("Lambda", 0x039B),
    ("Lcaron", 0x013D),
    ("Lcommaaccent", 0x013B),
    ("Ldot", 0x013F),
    ("Lslash", 0x0141),
    ("M", 0x004D),
    ("Mu", 0x039C),
    ("N", 0x004E),
    ("Nacute", 0x0143),
    ("Ncaron", 0x0147),
    ("Ncommaaccent", 0x0145),
    ("Ntilde", 0x00D1),
    ("Nu", 0x039D),
    ("O", 0x004F),
    ("OE", 0x0152),
    ("Oacute", 0x00D3),
    ("Obreve", 0x014E),
    ("Ocircumflex", 0x00D4),
    ("Odieresis", 0x00D6),
    ("Ograve", 0x00D2),
    ("Ohungarumlaut", 0x0150),
    ("Omacron", 0x014C),
    ("Omega", 0x03A9),
    ("Omicron", 0x039F),
    ("Oslash", 0x00D8),
    ("Otilde", 0x00D5),
    ("P", 0x0050),
    ("Phi", 0x03A6),
    ("Pi", 0x03A0),
    ("Psi", 0x03A8),
    ("Q", 0x0051),
    ("R", 0x0052),
    ("Racute", 0x0154),
    ("Rcaron", 0x0158),
    ("Rcommaaccent", 0x0156),
    ("Rho", 0x03A1),
    ("S", 0x0053),
    ("Sacute", 0x015A),
    ("Scaron", 0x0160),
    ("Scedilla", 0x015E),
    ("Scircumflex", 0x015C),
    ("Scommaaccent", 0x0218),
    ("Sigma", 0x03A3),
    ("T", 0x0054),
    ("Tau", 0x03A4),
    ("Tbar", 0x0166),
    ("Tcaron", 0x0164),
    ("Tcommaaccent", 0x0162),
    ("Theta", 0x0398),
    ("Thorn", 0x00DE),
    ("U", 0x0055),
    ("Uacute", 0x00DA),
    ("Ubreve", 0x016C),
    ("Ucircumflex", 0x00DB),
    ("Udieresis", 0x00DC),
    ("Ugrave", 0x00D9),
    ("Uhungarumlaut", 0x0170),
    ("Umacron", 0x016A),
    ("Uogonek", 0x0172),
    ("Upsilon", 0x03A5),
    ("Uring", 0x016E),
    ("Utilde", 0x0168),
    ("V", 0x0056),
    ("W", 0x0057),
    ("Wacute", 0x1E82),
    ("Wcircumflex", 0x0174),
    ("Wdieresis", 0x1E84),
    ("Wgrave", 0x1E80),
    ("X", 0x0058),
    ("Xi", 0x039E),
    ("Y", 0x0059),
    ("Yacute", 0x00DD),
    ("Ycircumflex", 0x0176),
    ("Ydieresis", 0x0178),
    ("Ygrave", 0x1EF2),
    ("Z", 0x005A),
    ("Zacute", 0x0179),
    ("Zcaron", 0x017D),
    ("Zdotaccent", 0x017B),
    ("Zeta", 0x0396),
    ("a", 0x0061),
    ("aacute", 0x00E1),
    ("abreve", 0x0103),
    ("acircumflex", 0x00E2),
    ("acute", 0x00B4),
    ("adieresis", 0x00E4),
    ("ae", 0x00E6),
    ("agrave", 0x00E0),
    ("alpha", 0x03B1),
    ("amacron", 0x0101),
    ("ampersand", 0x0026),
    ("aogonek", 0x0105),
    ("apple", 0xF8FF),
    ("approxequal", 0x2248),
    ("aring", 0x00E5),
    ("asciicircum", 0x005E),
    ("asciitilde", 0x007E),
    ("asterisk", 0x002A),
    ("at", 0x0040),
    ("atilde", 0x00E3),
    ("b", 0x0062),
    ("backslash", 0x005C),
    ("bar", 0x007C),
    ("beta", 0x03B2),
    ("braceleft", 0x007B),
    ("braceright", 0x007D),
    ("bracketleft", 0x005B),
    ("bracketright", 0x005D),
    ("breve", 0x02D8),
    ("brokenbar", 0x00A6),
    ("bullet", 0x2022),
    ("c", 0x0063),
    ("cacute", 0x0107),
    ("caron", 0x02C7),
    ("ccaron", 0x010D),
    ("ccedilla", 0x00E7),
    ("ccircumflex", 0x0109),
    ("cdotaccent", 0x010B),
    ("cedilla", 0x00B8),
    ("cent", 0x00A2),
    ("chi", 0x03C7),
    ("circumflex", 0x02C6),
    ("colon", 0x003A),
    ("comma", 0x002C),
    ("copyright", 0x00A9),
    ("currency", 0x00A4),
    ("d", 0x0064),
    ("dagger", 0x2020),
    ("daggerdbl", 0x2021),
    ("dcaron", 0x010F),
    ("dcroat", 0x0111),
    ("degree", 0x00B0),
    ("delta", 0x03B4),
    ("dieresis", 0x00A8),
    ("divide", 0x00F7),
    ("dollar", 0x0024),
    ("dotaccent", 0x02D9),
    ("dotlessi", 0x0131),
    ("e", 0x0065),
    ("eacute", 0x00E9),
    ("ebreve", 0x0115),
    ("ecaron", 0x011B),
    ("ecircumflex", 0x00EA),
    ("edieresis", 0x00EB),
    ("edotaccent", 0x0117),
    ("egrave", 0x00E8),
    ("eight", 0x0038),
    ("ellipsis", 0x2026),
    ("emdash", 0x2014),
    ("endash", 0x2013),
    ("eng", 0x014B),
    ("eogonek", 0x0119),
    ("epsilon", 0x03B5),
    ("equal", 0x003D),
    ("eta", 0x03B7),
    ("eth", 0x00F0),
    ("exclam", 0x0021),
    ("exclamdown", 0x00A1),
    ("f", 0x0066),
    ("ff", 0xFB00),
    ("ffi", 0xFB03),
    ("ffl", 0xFB04),
    ("fi", 0xFB01),
    ("five", 0x0035),
    ("fl", 0xFB02),
    ("florin", 0x0192),
    ("four", 0x0034),
    ("fraction", 0x2044),
    ("g", 0x0067),
    ("gamma", 0x03B3),
    ("gbreve", 0x011F),
    ("gcaron", 0x01E7),
    ("gcircumflex", 0x011D),
    ("gcommaaccent", 0x0123),
    ("gdotaccent", 0x0121),
    ("germandbls", 0x00DF),
    ("grave", 0x0060),
    ("greater", 0x003E),
    ("greaterequal", 0x2265),
    ("guillemotleft", 0x00AB),
    ("guillemotright", 0x00BB),
    ("guilsinglleft", 0x2039),
    ("guilsinglright", 0x203A),
    ("h", 0x0068),
    ("hbar", 0x0127),
    ("hcircumflex", 0x0125),
    ("hungarumlaut", 0x02DD),
    ("hyphen", 0x002D),
    ("i", 0x0069),
    ("iacute", 0x00ED),
    ("ibreve", 0x012D),
    ("icircumflex", 0x00EE),
    ("idieresis", 0x00EF),
    ("igrave", 0x00EC),
    ("ij", 0x0133),
    ("imacron", 0x012B),
    ("infinity", 0x221E),
    ("integral", 0x222B),
    ("iogonek", 0x012F),
    ("iota", 0x03B9),
    ("itilde", 0x0129),
    ("j", 0x006A),
    ("jcircumflex", 0x0135),
    ("k", 0x006B),
    ("kappa", 0x03BA),
    ("kcommaaccent", 0x0137),
    ("kgreenlandic", 0x0138),
    ("l", 0x006C),
    ("lacute", 0x013A),
    ("lambda", 0x03BB),
    ("lcaron", 0x013E),
    ("lcommaaccent", 0x013C),
    ("ldot", 0x0140),
    ("less", 0x003C),
    ("lessequal", 0x2264),
    ("logicalnot", 0x00AC),
    ("lozenge", 0x25CA),
    ("lslash", 0x0142),
    ("m", 0x006D),
    ("macron", 0x00AF),
    ("minus", 0x2212),
    ("mu", 0x00B5),
    ("multiply", 0x00D7),
    ("n", 0x006E),
    ("nacute", 0x0144),
    ("nbspace", 0x00A0),
    ("ncaron", 0x0148),
    ("ncommaaccent", 0x0146),
    ("nine", 0x0039),
    ("notequal", 0x2260),
    ("ntilde", 0x00F1),
    ("nu", 0x03BD),
    ("numbersign", 0x0023),
    ("o", 0x006F),
    ("oacute", 0x00F3),
    ("obreve", 0x014F),
    ("ocircumflex", 0x00F4),
    ("odieresis", 0x00F6),
    ("oe", 0x0153),
    ("ogonek", 0x02DB),
    ("ograve", 0x00F2),
    ("ohungarumlaut", 0x0151),
    ("omacron", 0x014D),
    ("omega", 0x03C9),
    ("omicron", 0x03BF),
    ("one", 0x0031),
    ("onehalf", 0x00BD),
    ("onequarter", 0x00BC),
    ("onesuperior", 0x00B9),
    ("ordfeminine", 0x00AA),
    ("ordmasculine", 0x00BA),
    ("oslash", 0x00F8),
    ("otilde", 0x00F5),
    ("p", 0x0070),
    ("paragraph", 0x00B6),
    ("parenleft", 0x0028),
    ("parenright", 0x0029),
    ("partialdiff", 0x2202),
    ("percent", 0x0025),
    ("period", 0x002E),
    ("periodcentered", 0x00B7),
    ("perthousand", 0x2030),
    ("phi", 0x03C6),
    ("pi", 0x03C0),
    ("plus", 0x002B),
    ("plusminus", 0x00B1),
    ("product", 0x220F),
    ("psi", 0x03C8),
    ("q", 0x0071),
    ("question", 0x003F),
    ("questiondown", 0x00BF),
    ("quotedbl", 0x0022),
    ("quotedblbase", 0x201E),
    ("quotedblleft", 0x201C),
    ("quotedblright", 0x201D),
    ("quoteleft", 0x2018),
    ("quoteright", 0x2019),
    ("quotesinglbase", 0x201A),
    ("quotesingle", 0x0027),
    ("r", 0x0072),
    ("racute", 0x0155),
    ("radical", 0x221A),
    ("rcaron", 0x0159),
    ("rcommaaccent", 0x0157),
    ("registered", 0x00AE),
    ("rho", 0x03C1),
    ("ring", 0x02DA),
    ("s", 0x0073),
    ("sacute", 0x015B),
    ("scaron", 0x0161),
    ("scedilla", 0x015F),
    ("scircumflex", 0x015D),
    ("scommaaccent", 0x0219),
    ("section", 0x00A7),
    ("semicolon", 0x003B),
    ("seven", 0x0037),
    ("sfthyphen", 0x00AD),
    ("sigma", 0x03C3),
    ("sigma1", 0x03C2),
    ("six", 0x0036),
    ("slash", 0x002F),
    ("space", 0x0020),
    ("sterling", 0x00A3),
    ("summation", 0x2211),
    ("t", 0x0074),
    ("tau", 0x03C4),
    ("tbar", 0x0167),
    ("tcaron", 0x0165),
    ("tcommaaccent", 0x0163),
    ("theta", 0x03B8),
    ("thorn", 0x00FE),
    ("three", 0x0033),
    ("threequarters", 0x00BE),
    ("threesuperior", 0x00B3),
    ("tilde", 0x02DC),
    ("trademark", 0x2122),
    ("two", 0x0032),
    ("twosuperior", 0x00B2),
    ("u", 0x0075),
    ("uacute", 0x00FA),
    ("ubreve", 0x016D),
    ("ucircumflex", 0x00FB),
    ("udieresis", 0x00FC),
    ("ugrave", 0x00F9),
    ("uhungarumlaut", 0x0171),
    ("umacron", 0x016B),
    ("underscore", 0x005F),
    ("uogonek", 0x0173),
    ("upsilon", 0x03C5),
    ("uring", 0x016F),
    ("utilde", 0x0169),
    ("v", 0x0076),
    ("w", 0x0077),
    ("wacute", 0x1E83),
    ("wcircumflex", 0x0175),
    ("wdieresis", 0x1E85),
    ("wgrave", 0x1E81),
    ("x", 0x0078),
    ("xi", 0x03BE),
    ("y", 0x0079),
    ("yacute", 0x00FD),
    ("ycircumflex", 0x0177),
    ("ydieresis", 0x00FF),
    ("yen", 0x00A5),
    ("ygrave", 0x1EF3),
    ("z", 0x007A),
    ("zacute", 0x017A),
    ("zcaron", 0x017E),
    ("zdotaccent", 0x017C),
    ("zero", 0x0030),
    ("zeta", 0x03B6),
];

#[test]
fn shared_base_tables() -> Result<(), PdfError> {
    let a = Encoding::from_header(&Header::parse(b"<< /BaseEncoding /WinAnsiEncoding >>", 64)?)?;
    let b = Encoding::from_header(&Header::parse(
        b"<< /BaseEncoding /WinAnsiEncoding /Differences [] >>",
        64,
    )?)?;
    let c = Encoding::from_header(&Header::parse(
        b"<< /BaseEncoding /WinAnsiEncoding /Differences [65 /B] >>",
        64,
    )?)?;
    assert!(Arc::ptr_eq(&a.table, &b.table));
    assert!(c.table.get().is_none());
    assert_eq!(c.translate_char(65), Some(66));
    assert_eq!(a.translate_char(65), Some(65));
    Ok(())
}
