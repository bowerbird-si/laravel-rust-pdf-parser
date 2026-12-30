//! `ToUnicode` CMap parser per ISO 32000-1 §9.10.3 and Adobe Technical Note #5014 / #5411.
//!
//! PHP equivalent: `Font::loadTranslateTable()`.

use std::collections::HashMap;

use crate::config::Config;
use crate::error::{LimitKind, PdfError};
use crate::lexer::{decode_utf16be_units, is_pdf_whitespace};

/// A parsed `ToUnicode` CMap translation table mapping character codes to UTF-8 strings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToUnicodeCMap {
    /// Source byte width determined from `begincodespacerange` / `beginbfchar` (at least 1).
    pub from_bytes: usize,
    /// Upper codespace byte width (at least 1).
    pub to_bytes: usize,
    /// Mapping from big-endian integer character code to decoded UTF-8 text.
    pub table: HashMap<u32, String>,
}

impl ToUnicodeCMap {
    /// Parses a `ToUnicode` CMap stream while enforcing `config.max_bfrange_span()` and
    /// `config.max_cmap_entries()`.
    pub fn parse(input: &[u8], config: &Config) -> Result<Self, PdfError> {
        Self::parse_counted(input, config).map(|(map, _)| map)
    }
    pub(crate) fn parse_counted(input: &[u8], config: &Config) -> Result<(Self, usize), PdfError> {
        let mut cmap = Self {
            from_bytes: 1,
            to_bytes: 1,
            table: HashMap::new(),
        };
        let mut mappings = 0usize;
        let mut saw_codespace = false;
        let mut saw_bfchar_width = false;

        let tokens = tokenize_cmap(input);
        let mut i = 0usize;

        while i < tokens.len() {
            match tokens[i] {
                CMapToken::Keyword(b"begincodespacerange") => {
                    i += 1;
                    while i < tokens.len() {
                        if matches!(tokens[i], CMapToken::Keyword(b"endcodespacerange")) {
                            i += 1;
                            break;
                        }
                        if let (Some(CMapToken::Hex(from_hex)), Some(CMapToken::Hex(to_hex))) =
                            (tokens.get(i), tokens.get(i + 1))
                        {
                            if !saw_codespace {
                                cmap.from_bytes = (hex_digit_count(from_hex) / 2).max(1);
                                cmap.to_bytes = (hex_digit_count(to_hex) / 2).max(1);
                                saw_codespace = true;
                            }
                            i += 2;
                        } else {
                            i += 1;
                        }
                    }
                }
                CMapToken::Keyword(b"beginbfchar") => {
                    i += 1;
                    while i < tokens.len() {
                        if matches!(tokens[i], CMapToken::Keyword(b"endbfchar")) {
                            i += 1;
                            break;
                        }
                        if let (Some(CMapToken::Hex(src_hex)), Some(CMapToken::Hex(dst_hex))) =
                            (tokens.get(i), tokens.get(i + 1))
                        {
                            if !saw_bfchar_width {
                                let w = (hex_digit_count(src_hex) / 2).max(1);
                                cmap.from_bytes = w;
                                saw_bfchar_width = true;
                            }
                            if let Some(src_code) = parse_hex_u32(src_hex) {
                                let dst_str = decode_cmap_target(dst_hex);
                                insert_bounded(&mut mappings, &mut cmap.table, src_code, dst_str, config)?;
                            }
                            i += 2;
                        } else {
                            i += 1;
                        }
                    }
                }
                CMapToken::Keyword(b"beginbfrange") => {
                    i += 1;
                    while i < tokens.len() {
                        if matches!(tokens[i], CMapToken::Keyword(b"endbfrange")) {
                            i += 1;
                            break;
                        }
                        let (Some(CMapToken::Hex(from_hex)), Some(CMapToken::Hex(to_hex))) =
                            (tokens.get(i), tokens.get(i + 1))
                        else {
                            i += 1;
                            continue;
                        };
                        let Some(start) = parse_hex_u32(from_hex) else {
                            i += 2;
                            continue;
                        };
                        let Some(end) = parse_hex_u32(to_hex) else {
                            i += 2;
                            continue;
                        };
                        if end < start {
                            i += 3;
                            continue;
                        }
                        let span_u64 = u64::from(end) - u64::from(start) + 1;
                        if span_u64 > config.max_bfrange_span() as u64 {
                            return Err(PdfError::LimitExceeded {
                                kind: LimitKind::CmapRangeSpan,
                                limit: config.max_bfrange_span(),
                            });
                        }

                        match tokens.get(i + 2) {
                            Some(CMapToken::Hex(dst_start_hex)) => {
                                let mut units = parse_utf16_units(dst_start_hex);
                                for offset in 0..span_u64 {
                                    #[allow(clippy::cast_possible_truncation)]
                                    let code = start.wrapping_add(offset as u32);
                                    let text = units_to_string(&units);
                                    insert_bounded(&mut mappings, &mut cmap.table, code, text, config)?;
                                    if let Some(last) = units.last_mut() {
                                        *last = last.wrapping_add(1);
                                    }
                                }
                                i += 3;
                            }
                            Some(CMapToken::ArrayStart) => {
                                i += 3;
                                let mut offset = 0u64;
                                while i < tokens.len() {
                                    match tokens[i] {
                                        CMapToken::ArrayEnd => {
                                            i += 1;
                                            break;
                                        }
                                        CMapToken::Hex(dst_hex) => {
                                            if offset < span_u64 {
                                                #[allow(clippy::cast_possible_truncation)]
                                                let code = start.wrapping_add(offset as u32);
                                                let text = decode_cmap_target(dst_hex);
                                                insert_bounded(
                                                    &mut mappings,
                                                    &mut cmap.table,
                                                    code,
                                                    text,
                                                    config,
                                                )?;
                                                offset += 1;
                                            }
                                            i += 1;
                                        }
                                        _ => {
                                            i += 1;
                                        }
                                    }
                                }
                            }
                            _ => {
                                i += 2;
                            }
                        }
                    }
                }
                _ => {
                    i += 1;
                }
            }
        }

        Ok((cmap, mappings))
    }
}

fn insert_bounded(
    mappings: &mut usize,
    table: &mut HashMap<u32, String>,
    code: u32,
    text: String,
    config: &Config,
) -> Result<(), PdfError> {
    *mappings += 1;
    if *mappings > config.max_cmap_entries() {
        return Err(PdfError::LimitExceeded {
            kind: LimitKind::CmapEntries,
            limit: config.max_cmap_entries(),
        });
    }
    if text.len() > 256 {
        return Err(PdfError::LimitExceeded {
            kind: LimitKind::CmapTargetBytes,
            limit: 256,
        });
    }
    table.insert(code, text);
    Ok(())
}

#[derive(Clone, Copy, Debug)]
enum CMapToken<'a> {
    Hex(&'a [u8]),
    Keyword(&'a [u8]),
    ArrayStart,
    ArrayEnd,
}

fn tokenize_cmap(input: &[u8]) -> Vec<CMapToken<'_>> {
    let mut tokens = Vec::new();
    let mut pos = 0usize;

    while pos < input.len() {
        let b = input[pos];
        if is_pdf_whitespace(b) {
            pos += 1;
            continue;
        }
        if b == b'%' {
            pos += 1;
            while pos < input.len() && input[pos] != b'\n' && input[pos] != b'\r' {
                pos += 1;
            }
            continue;
        }
        if b == b'<' {
            let start = pos + 1;
            pos = start;
            while pos < input.len() && input[pos] != b'>' {
                pos += 1;
            }
            tokens.push(CMapToken::Hex(&input[start..pos]));
            if pos < input.len() {
                pos += 1;
            }
            continue;
        }
        if b == b'[' {
            tokens.push(CMapToken::ArrayStart);
            pos += 1;
            continue;
        }
        if b == b']' {
            tokens.push(CMapToken::ArrayEnd);
            pos += 1;
            continue;
        }
        if b == b'(' {
            // Skip literal string safely.
            pos += 1;
            let mut depth = 1usize;
            while pos < input.len() && depth > 0 {
                match input[pos] {
                    b'\\' => pos = pos.saturating_add(2),
                    b'(' => {
                        depth += 1;
                        pos += 1;
                    }
                    b')' => {
                        depth -= 1;
                        pos += 1;
                    }
                    _ => pos += 1,
                }
            }
            continue;
        }
        if b == b'/' {
            pos += 1;
            while pos < input.len()
                && !is_pdf_whitespace(input[pos])
                && !matches!(input[pos], b'<' | b'>' | b'[' | b']' | b'(' | b')' | b'/' | b'%')
            {
                pos += 1;
            }
            continue;
        }
        let start = pos;
        while pos < input.len()
            && !is_pdf_whitespace(input[pos])
            && !matches!(input[pos], b'<' | b'>' | b'[' | b']' | b'(' | b')' | b'/' | b'%')
        {
            pos += 1;
        }
        if pos > start {
            tokens.push(CMapToken::Keyword(&input[start..pos]));
        } else {
            pos += 1;
        }
    }

    tokens
}

fn hex_digit_count(slice: &[u8]) -> usize {
    slice.iter().filter(|b| b.is_ascii_hexdigit()).count()
}

fn parse_hex_u32(slice: &[u8]) -> Option<u32> {
    let mut val = 0u32;
    let mut digits = 0usize;
    for &b in slice {
        if let Some(n) = hex_nibble(b) {
            if digits >= 8 {
                return None;
            }
            val = (val << 4) | u32::from(n);
            digits += 1;
        }
    }
    if digits == 0 { None } else { Some(val) }
}

fn parse_utf16_units(slice: &[u8]) -> Vec<u16> {
    let digits: Vec<u8> = slice.iter().copied().filter(|b| b.is_ascii_hexdigit()).collect();
    if digits.is_empty() {
        return Vec::new();
    }
    if digits.len() <= 2 {
        let mut v = 0u16;
        for d in digits {
            v = (v << 4) | u16::from(hex_nibble(d).unwrap_or(0));
        }
        return vec![v];
    }
    let mut raw = Vec::with_capacity(digits.len().div_ceil(2));
    let mut i = 0;
    while i < digits.len() {
        let hi = hex_nibble(digits[i]).unwrap_or(0);
        let lo = digits.get(i + 1).and_then(|&b| hex_nibble(b)).unwrap_or(0);
        raw.push((hi << 4) | lo);
        i += 2;
    }
    let mut units = Vec::with_capacity(raw.len().div_ceil(2));
    let mut j = 0;
    while j + 1 < raw.len() {
        units.push(u16::from_be_bytes([raw[j], raw[j + 1]]));
        j += 2;
    }
    if j < raw.len() {
        units.push(u16::from(raw[j]));
    }
    units
}

fn decode_cmap_target(slice: &[u8]) -> String {
    let digits: Vec<u8> = slice.iter().copied().filter(|b| b.is_ascii_hexdigit()).collect();
    if digits.is_empty() {
        return String::new();
    }
    if digits.len() <= 2 {
        let mut v = 0u32;
        for d in digits {
            v = (v << 4) | u32::from(hex_nibble(d).unwrap_or(0));
        }
        return char::from_u32(v).map_or_else(|| "?".to_owned(), |c| c.to_string());
    }
    let mut raw = Vec::with_capacity(digits.len().div_ceil(2));
    let mut i = 0;
    while i < digits.len() {
        let hi = hex_nibble(digits[i]).unwrap_or(0);
        let lo = digits.get(i + 1).and_then(|&b| hex_nibble(b)).unwrap_or(0);
        raw.push((hi << 4) | lo);
        i += 2;
    }
    decode_utf16be_units(&raw)
}

fn units_to_string(units: &[u16]) -> String {
    char::decode_utf16(units.iter().copied())
        .map(|r| r.unwrap_or('\u{FFFD}'))
        .collect()
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}
