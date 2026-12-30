//! PDF font metadata, character decoding, `TJ` spacing heuristics, text width calculation,
//! and static PDF string decoding helpers.
//!
//! PHP equivalent: `Smalot\PdfParser\Font` and `Smalot\PdfParser\Font\*`.

use std::collections::{BTreeMap, HashMap};

use crate::cmap::ToUnicodeCMap;
use crate::element::{Header, MetadataValue};
use crate::encoding::{Encoding, decode_named_encoding, decode_win_ansi};
use crate::lexer::{decode_name_entities, decode_utf16be_units, unescape_literal_string};
use std::sync::Arc;

/// PDF font subtype per ISO 32000-1 §9.6–§9.7.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FontSubtype {
    /// Composite Type 0 font.
    Type0,
    /// PostScript Type 1 font.
    Type1,
    /// TrueType font.
    TrueType,
    /// Type 3 user-defined font.
    Type3,
    /// CIDFont Type 0.
    CidFontType0,
    /// CIDFont Type 2.
    CidFontType2,
    /// Any other or unspecified subtype.
    Other(String),
}

impl FontSubtype {
    /// Parses a `/Subtype` name into a [`FontSubtype`].
    #[must_use]
    pub fn from_name(name: &str) -> Self {
        match name {
            "Type0" => Self::Type0,
            "Type1" => Self::Type1,
            "TrueType" => Self::TrueType,
            "Type3" => Self::Type3,
            "CIDFontType0" => Self::CidFontType0,
            "CIDFontType2" => Self::CidFontType2,
            other => Self::Other(other.to_owned()),
        }
    }

    /// Returns the PDF subtype name string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Type0 => "Type0",
            Self::Type1 => "Type1",
            Self::TrueType => "TrueType",
            Self::Type3 => "Type3",
            Self::CidFontType0 => "CIDFontType0",
            Self::CidFontType2 => "CIDFontType2",
            Self::Other(s) => s.as_str(),
        }
    }

    /// Returns the PHP-style class short name (`FontType1`, `FontTrueType`, `FontType0`, etc.).
    #[must_use]
    pub fn php_class_name(&self) -> &'static str {
        match self {
            Self::Type0 => "FontType0",
            Self::Type1 => "FontType1",
            Self::TrueType => "FontTrueType",
            Self::Type3 => "FontType3",
            Self::CidFontType0 => "FontCIDFontType0",
            Self::CidFontType2 => "FontCIDFontType2",
            Self::Other(_) => "Font",
        }
    }
}

/// An operand in a `Tj`/`TJ` text-showing command passed to [`Font::decode_text`].
#[derive(Clone, Debug, PartialEq)]
pub enum TextOperand {
    /// Literal string `(...)` bytes (before PDF literal unescaping).
    LiteralString(Vec<u8>),
    /// Hexadecimal string `<...>` inner ASCII hex bytes.
    HexString(Vec<u8>),
    /// Numeric kerning adjustment in thousandths of a text-space unit.
    Spacing(f64),
}

/// Resolved PDF font used for text decoding and width calculation.
///
/// PHP equivalent: `Smalot\PdfParser\Font`.
#[derive(Clone, Debug)]
pub struct Font {
    name: String,
    subtype: FontSubtype,
    header: Arc<Header>,
    encoding_name: Option<String>,
    encoding: Option<Arc<Encoding>>,
    cmap: Option<Arc<ToUnicodeCMap>>,
    custom_table: Option<HashMap<u32, String>>,
    has_descendant_fonts: bool,
    first_char: Option<u32>,
    last_char: Option<u32>,
    width_index: std::sync::OnceLock<WidthIndex>,
    widths: Arc<[f64]>,
}
pub(crate) type WidthIndex = (HashMap<String, u32>, Vec<(u32, u32, u32)>);

impl Default for Font {
    fn default() -> Self {
        Self::empty()
    }
}

impl Font {
    /// Creates an empty fallback font (used when a page has no fonts).
    #[must_use]
    pub fn empty() -> Self {
        Self {
            name: "[Unknown]".to_owned(),
            subtype: FontSubtype::Other(String::new()),
            header: Arc::new(Header::new()),
            encoding_name: None,
            encoding: None,
            cmap: None,
            custom_table: None,
            width_index: Default::default(),
            has_descendant_fonts: false,
            first_char: None,
            last_char: None,
            widths: Arc::default(),
        }
    }

    /// Constructs a [`Font`] from its resolved dictionary header, optional encoding, and optional
    /// `ToUnicode` CMap.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_parts(
        header: Header,
        encoding_name: Option<String>,
        encoding: Option<Arc<Encoding>>,
        cmap: Option<Arc<ToUnicodeCMap>>,
        has_descendant_fonts: bool,
        widths: Arc<[f64]>,
    ) -> Self {
        let name = header
            .get("BaseFont")
            .as_name()
            .filter(|s| !s.is_empty())
            .map_or_else(|| "[Unknown]".to_owned(), str::to_owned);
        let subtype = FontSubtype::from_name(header.get("Subtype").as_name().unwrap_or(""));
        let first_char = header
            .get("FirstChar")
            .as_usize()
            .and_then(|v| u32::try_from(v).ok());
        let last_char = header
            .get("LastChar")
            .as_usize()
            .and_then(|v| u32::try_from(v).ok());

        Self {
            name,
            subtype,
            header: Arc::new(header),
            encoding_name,
            encoding,
            cmap,
            custom_table: None,
            width_index: Default::default(),
            has_descendant_fonts,
            first_char,
            last_char,
            widths,
        }
    }

    /// Returns the font's `/BaseFont` name, or `"[Unknown]"` if absent.
    ///
    /// PHP equivalent: `Font::getName()`.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the font's `/Subtype` name (e.g. `"Type1"`, `"TrueType"`, `"Type0"`).
    ///
    /// PHP equivalent: `Font::getType()`.
    #[must_use]
    pub fn font_type(&self) -> &str {
        self.subtype.as_str()
    }

    /// Returns the structured [`FontSubtype`].
    #[must_use]
    pub fn subtype(&self) -> &FontSubtype {
        &self.subtype
    }

    /// Returns the font's effective encoding name (defaulting to `"Ansi"`).
    #[must_use]
    pub fn encoding_name(&self) -> &str {
        if let Some(ref enc) = self.encoding {
            return enc.base_encoding();
        }
        self.encoding_name.as_deref().unwrap_or("Ansi")
    }

    /// Returns `true` if this font references `/DescendantFonts` (composite Type 0 font).
    #[must_use]
    pub const fn has_descendant_fonts(&self) -> bool {
        self.has_descendant_fonts
    }

    /// Returns the font's underlying header dictionary.
    #[must_use]
    pub fn header(&self) -> &Header {
        &self.header
    }

    /// Returns the font's details map (`Name`, `Type`, `Encoding`, plus header details).
    ///
    /// PHP equivalent: `Font::getDetails(bool $deep = true)`.
    #[must_use]
    pub fn details(&self, deep: bool) -> BTreeMap<String, MetadataValue> {
        let mut out = self.header.details(deep);
        out.insert("Name".to_owned(), MetadataValue::String(self.name.clone()));
        out.insert(
            "Type".to_owned(),
            MetadataValue::String(self.subtype.as_str().to_owned()),
        );
        out.insert(
            "Encoding".to_owned(),
            MetadataValue::String(self.encoding_name().to_owned()),
        );
        out
    }

    /// Overrides the font's character-code translation table.
    ///
    /// PHP equivalent: `Font::setTable(array $table)`.
    pub fn set_table(&mut self, table: HashMap<u32, String>) {
        self.width_index.take();
        self.custom_table = Some(table);
    }

    /// Translates a raw character code byte sequence using the font's translation table.
    ///
    /// PHP equivalent: `Font::translateChar(string $char, bool $useDefault = true)`.
    #[must_use]
    pub fn translate_char(&self, bytes: &[u8], use_default: bool) -> String {
        let code = bytes_to_u32(bytes);
        if let Some(ref custom) = self.custom_table
            && let Some(mapped) = custom.get(&code)
        {
            return mapped.clone();
        }
        if let Some(ref cmap) = self.cmap
            && let Some(mapped) = cmap.lookup(code)
        {
            return mapped;
        }
        if use_default {
            return "?".to_owned();
        }
        if bytes.len() == 1 {
            if let Some(ref enc) = self.encoding
                && enc.base_encoding() == "WinAnsiEncoding"
                && let Some(cp) = enc.translate_char(bytes[0])
            {
                return uchr(f64::from(cp));
            }
            return String::from_utf8_lossy(bytes).into_owned();
        }
        String::from_utf8_lossy(bytes).into_owned()
    }

    /// Decodes a raw byte string (after PDF string unescaping) into UTF-8 using this font's
    /// `ToUnicode` CMap, `/Encoding`, or Windows-1252 fallback.
    ///
    /// PHP equivalent: `Font::decodeContent(string $text)`.
    pub fn decode_content(&self, bytes: &[u8]) -> Result<String, crate::PdfError> {
        let work = crate::budget::Extraction::default();
        work.finish(self.content_counted(bytes, &work))
    }
    pub(crate) fn content_counted(&self, bytes: &[u8], work: &crate::budget::Extraction) -> String {
        if !work.decode(bytes.len()) {
            return String::new();
        }
        let s = self.decode_bytes(bytes, work);
        if work.decode(s.len()) { s } else { String::new() }
    }
    fn decode_bytes(&self, bytes: &[u8], work: &crate::budget::Extraction) -> String {
        if bytes.is_empty() {
            return String::new();
        }

        // 1. UTF-16BE BOM (`0xFE 0xFF`).
        if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
            return decode_utf16be_units(rest);
        }

        // 2. Custom table or ToUnicode CMap: chunk by codespace_from_bytes and delegate to
        //    translate_char(chunk, false) per SPEC §3.7 (raw-byte passthrough on unmapped codes).
        if self.custom_table.is_some() || self.cmap.is_some() {
            let chunk_len = self.cmap.as_ref().map_or(1, |c| c.from_bytes).max(1);
            let mut out = Vec::new();
            for chunk in bytes.chunks(chunk_len) {
                let code = chunk.iter().fold(0u32, |acc, &v| (acc << 8) | u32::from(v));
                let mapped = self
                    .custom_table
                    .as_ref()
                    .and_then(|t| t.get(&code).cloned())
                    .or_else(|| self.cmap.as_ref().and_then(|m| m.lookup(code)));
                let mapped = mapped.or_else(|| {
                    (chunk.len() == 1
                        && self
                            .encoding
                            .as_ref()
                            .is_some_and(|e| e.base_encoding() == "WinAnsiEncoding"))
                    .then(|| self.translate_char(chunk, false))
                });
                let b = mapped.as_ref().map_or(chunk, String::as_bytes);
                if !crate::budget::Extraction::add(&work.bytes, b.len(), 16 << 20) {
                    return String::new();
                }
                out.extend_from_slice(b);
            }
            return String::from_utf8_lossy(&out).into_owned();
        }
        // 3. Encoding dictionary or named encoding.
        if let Some(ref enc) = self.encoding {
            return enc.decode_bytes(bytes);
        }
        if let Some(ref enc_name) = self.encoding_name {
            if let Some(decoded) = decode_named_encoding(enc_name, bytes) {
                return decoded;
            }
            if let Ok(s) = std::str::from_utf8(bytes) {
                return s.to_owned();
            }
            return decode_win_ansi(bytes);
        }

        // 4. Default: valid UTF-8 as-is, else Windows-1252.
        if let Ok(s) = std::str::from_utf8(bytes) {
            s.to_owned()
        } else {
            decode_win_ansi(bytes)
        }
    }

    /// Decodes a sequence of `Tj`/`TJ` operands with kerning-based word-space insertion.
    ///
    /// PHP equivalent: `Font::decodeText(array $commands, float $fontFactor = 4)`.
    pub fn decode_text(
        &self,
        operands: &[TextOperand],
        font_factor: f64,
        font_space_limit: i32,
    ) -> Result<String, crate::PdfError> {
        let work = crate::budget::Extraction::default();
        work.finish(self.decode_counted(operands, font_factor, font_space_limit, &work))
    }
    pub(crate) fn decode_counted(
        &self,
        operands: &[TextOperand],
        font_factor: f64,
        font_space_limit: i32,
        work: &crate::budget::Extraction,
    ) -> String {
        let factor = if font_factor.is_finite() && font_factor != 0.0 {
            font_factor.abs()
        } else {
            4.0
        };
        let threshold = f64::from(font_space_limit) * factor / 4.0;

        // Group string operands into word slots, splitting whenever a numeric adjustment
        // is strictly less than `threshold`.
        let mut word_slots: Vec<Vec<u8>> = vec![Vec::new()];

        for op in operands {
            match op {
                TextOperand::LiteralString(raw) => {
                    let unescaped = unescape_literal_string(raw);
                    if let Some(slot) = word_slots.last_mut() {
                        slot.extend_from_slice(&unescaped);
                    }
                }
                TextOperand::HexString(raw_hex) => {
                    let decoded_bytes = decode_raw_hex_bytes(raw_hex);
                    if let Some(slot) = word_slots.last_mut() {
                        slot.extend_from_slice(&decoded_bytes);
                    }
                }
                TextOperand::Spacing(adj) => {
                    if *adj < threshold {
                        word_slots.push(Vec::new());
                    }
                }
            }
        }

        // Decode each slot, replacing tabs with spaces.
        let mut decoded_words: Vec<String> = word_slots
            .into_iter()
            .filter(|slot| !slot.is_empty())
            .map(|slot| {
                let before = work.bytes.get();
                let word = self.content_counted(&slot, work);
                let extra = word.len().saturating_sub(work.bytes.get().saturating_sub(before));
                if !crate::budget::Extraction::add(&work.bytes, extra, 16 << 20) {
                    return String::new();
                }
                word.replace('\t', " ")
            })
            .collect();

        if decoded_words.is_empty() {
            return String::new();
        }

        // Remove interior space-only slots (preserving leading and trailing slots).
        if decoded_words.len() > 2 {
            let last_idx = decoded_words.len() - 1;
            let mut filtered = Vec::with_capacity(decoded_words.len());
            for (idx, word) in decoded_words.into_iter().enumerate() {
                if idx == 0 || idx == last_idx || !word.bytes().all(|b| b == b' ') {
                    filtered.push(word);
                }
            }
            decoded_words = filtered;
        }

        // Join remaining words with `" "` while collapsing boundary spaces so `"a "` + `"b"`
        // becomes `"a b"`, and `"a "` + `" b"` becomes `"a  b"`.
        let mut result = String::new();
        for (idx, word) in decoded_words.iter().enumerate() {
            if idx == 0 {
                result.push_str(word);
            } else {
                if result.ends_with(' ') {
                    result.push_str(word);
                } else {
                    result.push(' ');
                    result.push_str(word);
                }
            }
        }
        result
    }

    /// Calculates the total width of `text` using the font's `/Widths`, `/FirstChar`, `/LastChar`,
    /// and inverted translation table.
    ///
    /// Returns `(total_width, missing_chars)`, where `total_width` is `None` if no character had a
    /// matching width entry.
    ///
    /// PHP equivalent: `Font::calculateTextWidth(string $text, ?array &$missing = null)`.
    #[must_use]
    pub fn calculate_text_width(&self, text: &str) -> (Option<f64>, Vec<String>) {
        let mut missing = Vec::new();
        let (Some(first_char), Some(last_char)) = (self.first_char, self.last_char) else {
            for ch in text.chars() {
                missing.push(ch.to_string());
            }
            return (None, missing);
        };

        // Invert translation table: UTF-8 string -> character code.
        let index = match (&self.cmap, &self.custom_table) {
            (Some(map), None) => &map.width_index,
            _ => &self.width_index,
        };
        let (reverse, spans) = index.get_or_init(|| {
            let mut reverse: HashMap<String, u32> = HashMap::new();
            if let Some(ref custom) = self.custom_table {
                for (&code, val) in custom {
                    reverse.entry(val.clone()).or_insert(code);
                }
            } else if let Some(ref cmap) = self.cmap {
                for (&code, val) in &cmap.table {
                    reverse.entry(val.clone()).or_insert(code);
                }
            }

            let spans = self
                .cmap
                .as_ref()
                .map(|map| map.width_ranges())
                .unwrap_or_default();
            (reverse, spans)
        });
        let mut total = 0.0f64;
        let mut found_any = false;

        for ch in text.chars() {
            let s = ch.to_string();
            let code_opt = reverse
                .get(s.as_str())
                .copied()
                .or_else(|| {
                    let cp = u32::from(ch);
                    let i = spans.partition_point(|(_, hi, _)| *hi < cp);
                    let (lo, _, base) = spans.get(i)?;
                    Some(base + cp.checked_sub(*lo)?)
                })
                .or_else(|| {
                    if self.custom_table.is_none() && self.cmap.is_none() {
                        let cp = u32::from(ch);
                        if cp <= 255 { Some(cp) } else { None }
                    } else {
                        None
                    }
                });

            let width_opt = code_opt.and_then(|code| {
                if code >= first_char && code <= last_char {
                    let idx = usize::try_from(code - first_char).ok()?;
                    self.widths.get(idx).copied()
                } else {
                    None
                }
            });

            if let Some(w) = width_opt {
                total += w;
                found_any = true;
            } else {
                missing.push(s);
            }
        }

        if found_any {
            (Some(total), missing)
        } else {
            (None, missing)
        }
    }
}

/// Decodes octal escapes (`\d`, `\dd`, `\ddd`) and escaped parentheses/backslashes in a PDF string
/// without corrupting `\\` backslashes.
///
/// PHP equivalent: `Font::decodeOctal(string $text)`.
///
/// ```
/// use laravel_rust_pdf_parser_core::decode_octal;
///
/// assert_eq!(decode_octal(r"\101\102\\\103\(x\)"), r"AB\C(x)");
/// ```
#[must_use]
pub fn decode_octal(input: &str) -> String {
    let raw = input.as_bytes();
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'\\' {
            if let Some(&next) = raw.get(i + 1) {
                match next {
                    b'\\' | b'(' | b')' => {
                        out.push(next);
                        i += 2;
                    }
                    b'0'..=b'7' => {
                        let mut val = u16::from(next - b'0');
                        i += 2;
                        for _ in 0..2 {
                            if let Some(&d) = raw.get(i)
                                && (b'0'..=b'7').contains(&d)
                            {
                                val = (val << 3) | u16::from(d - b'0');
                                i += 1;
                            } else {
                                break;
                            }
                        }
                        #[allow(clippy::cast_possible_truncation)]
                        out.push((val & 0xFF) as u8);
                    }
                    _ => {
                        out.push(b'\\');
                        i += 1;
                    }
                }
            } else {
                out.push(b'\\');
                i += 1;
            }
        } else {
            out.push(raw[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Decodes `<...>` hexadecimal chunks in a string, skipping input that contains `<?xml`.
///
/// PHP equivalent: `Font::decodeHexadecimal(string $hexa, bool $addBraces = false)`.
///
/// ```
/// use laravel_rust_pdf_parser_core::decode_hexadecimal;
///
/// assert_eq!(decode_hexadecimal("<48 65 6C 6C 6F>", false), "Hello");
/// ```
#[must_use]
pub fn decode_hexadecimal(input: &str, add_braces: bool) -> String {
    if input.contains("<?xml") {
        return input.to_owned();
    }

    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'<'
            && let Some(rel_end) = bytes[i + 1..].iter().position(|&b| b == b'>')
        {
            let inner = &bytes[i + 1..i + 1 + rel_end];
            if inner
                .iter()
                .all(|&b| b.is_ascii_hexdigit() || b.is_ascii_whitespace())
                && inner.iter().any(|b| b.is_ascii_hexdigit())
            {
                let decoded = decode_raw_hex_bytes(inner);
                let text = String::from_utf8_lossy(&decoded);
                if add_braces {
                    out.push('(');
                    for ch in text.chars() {
                        match ch {
                            '\\' | '(' | ')' => {
                                out.push('\\');
                                out.push(ch);
                            }
                            _ => out.push(ch),
                        }
                    }
                    out.push(')');
                } else {
                    out.push_str(&text);
                }
                i += rel_end + 2;
                continue;
            }
        }
        // Advance one UTF-8 char.
        if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    out
}

/// Decodes `#XX` hexadecimal byte escapes in a PDF name.
///
/// PHP equivalent: `Font::decodeEntities(string $text)`.
///
/// ```
/// use laravel_rust_pdf_parser_core::decode_entities;
///
/// assert_eq!(decode_entities("Hello#20World#21"), "Hello World!");
/// ```
#[must_use]
pub fn decode_entities(input: &str) -> String {
    decode_name_entities(input.as_bytes())
}

/// Decodes a UTF-16BE byte slice prefixed with BOM (`0xFE 0xFF`) to UTF-8; returns non-BOM bytes
/// as UTF-8 (lossy if non-UTF-8).
///
/// PHP equivalent: `Font::decodeUnicode(string $text)`.
///
/// ```
/// use laravel_rust_pdf_parser_core::decode_unicode;
///
/// assert_eq!(decode_unicode(&[0xFE, 0xFF, 0x00, 0x48, 0x00, 0x69]), "Hi");
/// assert_eq!(decode_unicode(b"Hello"), "Hello");
/// ```
#[must_use]
pub fn decode_unicode(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        decode_utf16be_units(rest)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

/// Converts a numeric Unicode code point to a UTF-8 string, returning `"?"` for non-finite or
/// out-of-range values.
///
/// PHP equivalent: `Font::uchr(int|float $code)`.
///
/// ```
/// use laravel_rust_pdf_parser_core::uchr;
///
/// assert_eq!(uchr(8364.0), "\u{20AC}");
/// assert_eq!(uchr(f64::INFINITY), "?");
/// assert_eq!(uchr(f64::NAN), "?");
/// ```
#[must_use]
pub fn uchr(code: f64) -> String {
    if !code.is_finite() || code < 0.0 || code > f64::from(0x10_FFFFu32) {
        return "?".to_owned();
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let cp = code as u32;
    char::from_u32(cp).map_or_else(|| "?".to_owned(), |c| c.to_string())
}

pub(crate) fn decode_raw_hex_bytes(inner: &[u8]) -> Vec<u8> {
    let digits: Vec<u8> = inner.iter().copied().filter(|b| b.is_ascii_hexdigit()).collect();
    let mut out = Vec::with_capacity(digits.len().div_ceil(2));
    let mut i = 0;
    while i < digits.len() {
        let hi = hex_nibble(digits[i]).unwrap_or(0);
        let lo = digits.get(i + 1).and_then(|&b| hex_nibble(b)).unwrap_or(0);
        out.push((hi << 4) | lo);
        i += 2;
    }
    out
}

fn bytes_to_u32(bytes: &[u8]) -> u32 {
    let mut val = 0u32;
    for &b in bytes.iter().take(4) {
        val = (val << 8) | u32::from(b);
    }
    val
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[test]
fn range_widths() -> Result<(), crate::PdfError> {
    let mut f = Font::empty();
    f.first_char = Some(1);
    f.last_char = Some(4);
    f.widths = Arc::from([10., 20., 30., 40.]);
    f.cmap = Some(Arc::new(ToUnicodeCMap::parse(
        b"2 beginbfrange\n<01> <03> <0041>\n<04> <04> <0042>\nendbfrange",
        &crate::Config::new(),
    )?));
    assert_eq!(f.calculate_text_width("ABC?"), (Some(80.), vec!["?".to_owned()]));
    Ok(())
}
