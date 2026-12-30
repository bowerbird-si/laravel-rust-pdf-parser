//! `ToUnicode` CMap parser per ISO 32000-1 §9.10.3 and Adobe Technical Note #5014 / #5411.
//!
//! PHP equivalent: `Font::loadTranslateTable()`.

use std::collections::HashMap;

use crate::config::Config;
use crate::error::{LimitKind, PdfError};
use crate::lexer::{decode_utf16be_units, is_pdf_whitespace};

/// A parsed `ToUnicode` CMap translation table mapping character codes to UTF-8 strings.
#[derive(Clone, Debug, Default, Eq)]
pub struct ToUnicodeCMap {
    pub(crate) width_index: std::sync::OnceLock<crate::font::WidthIndex>,
    /// Source byte width determined from `begincodespacerange` / `beginbfchar` (at least 1).
    pub from_bytes: usize,
    /// Upper codespace byte width (at least 1).
    pub to_bytes: usize,
    /// Mapping from big-endian integer character code to decoded UTF-8 text.
    pub table: HashMap<u32, String>,
    ranges: Vec<(u32, u32, Vec<u16>)>,
}

impl PartialEq for ToUnicodeCMap {
    fn eq(&self, other: &Self) -> bool {
        self.from_bytes == other.from_bytes
            && self.to_bytes == other.to_bytes
            && self.table == other.table
            && self.ranges == other.ranges
    }
}

impl ToUnicodeCMap {
    // Higher source indices take precedence between successive endpoints.
    fn normalize_ranges(&mut self) {
        self.ranges = normalize(std::mem::take(&mut self.ranges), |units, delta| {
            let mut base = units.clone();
            if let Some(last) = base.last_mut() {
                *last = last.wrapping_add(u16::try_from(delta & 65535).unwrap_or_default());
            }
            base
        })
    }
    pub(crate) fn width_ranges(&self) -> Vec<(u32, u32, u32)> {
        let spans = self
            .ranges
            .iter()
            .filter_map(|(lo, hi, units)| {
                let [unit] = units.as_slice() else { return None };
                let start = u32::from(*unit);
                Some((start, start + (hi - lo), *lo))
            })
            .collect();
        normalize(spans, |base, delta| base + delta)
    }
    /// Resolves an explicit mapping or a sequential range without expanding the range.
    #[must_use]
    pub fn lookup(&self, code: u32) -> Option<String> {
        if let Some(s) = self.table.get(&code) {
            return Some(s.clone());
        }
        let index = self.ranges.partition_point(|(_, hi, _)| *hi < code);
        let (lo, _, units) = self.ranges.get(index)?;
        if code < *lo {
            return None;
        }
        let mut out = units.clone();
        if let Some(v) = out.last_mut() {
            *v = v.wrapping_add(u16::try_from((code - lo) & 65535).ok()?);
        }
        Some(units_to_string(&out))
    }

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
            ranges: vec![],
            width_index: Default::default(),
        };
        let mut mappings = 0usize;
        let mut saw_codespace = false;
        let mut saw_bfchar_width = false;

        let mut source = tokenize_cmap(input);
        let mut tokens: std::collections::VecDeque<_> = source.by_ref().take(3).collect();
        let mut advance = |queue: &mut std::collections::VecDeque<_>, count: usize| {
            for _ in 0..count {
                queue.pop_front();
                if let Some(token) = source.next() {
                    queue.push_back(token);
                }
            }
        };

        while !tokens.is_empty() {
            match tokens[0] {
                CMapToken::Keyword(b"begincodespacerange") => {
                    advance(&mut tokens, 1);
                    while !tokens.is_empty() {
                        if matches!(tokens[0], CMapToken::Keyword(b"endcodespacerange")) {
                            advance(&mut tokens, 1);
                            break;
                        }
                        if let (Some(CMapToken::Hex(from_hex)), Some(CMapToken::Hex(to_hex))) =
                            (tokens.front(), tokens.get(1))
                        {
                            if !saw_codespace {
                                cmap.from_bytes = (hex_digit_count(from_hex) / 2).max(1);
                                cmap.to_bytes = (hex_digit_count(to_hex) / 2).max(1);
                                saw_codespace = true;
                            }
                            advance(&mut tokens, 2);
                        } else {
                            advance(&mut tokens, 1);
                        }
                    }
                }
                CMapToken::Keyword(b"beginbfchar") => {
                    advance(&mut tokens, 1);
                    while !tokens.is_empty() {
                        if matches!(tokens[0], CMapToken::Keyword(b"endbfchar")) {
                            advance(&mut tokens, 1);
                            break;
                        }
                        if let (Some(CMapToken::Hex(src_hex)), Some(CMapToken::Hex(dst_hex))) =
                            (tokens.front(), tokens.get(1))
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
                            advance(&mut tokens, 2);
                        } else {
                            advance(&mut tokens, 1);
                        }
                    }
                }
                CMapToken::Keyword(b"beginbfrange") => {
                    advance(&mut tokens, 1);
                    while !tokens.is_empty() {
                        if matches!(tokens[0], CMapToken::Keyword(b"endbfrange")) {
                            advance(&mut tokens, 1);
                            break;
                        }
                        let (Some(CMapToken::Hex(from_hex)), Some(CMapToken::Hex(to_hex))) =
                            (tokens.front(), tokens.get(1))
                        else {
                            advance(&mut tokens, 1);
                            continue;
                        };
                        let Some(start) = parse_hex_u32(from_hex) else {
                            advance(&mut tokens, 2);
                            continue;
                        };
                        let Some(end) = parse_hex_u32(to_hex) else {
                            advance(&mut tokens, 2);
                            continue;
                        };
                        if end < start {
                            advance(&mut tokens, 3);
                            continue;
                        }
                        if matches!(tokens.get(2), Some(CMapToken::Hex([]))) {
                            advance(&mut tokens, 3);
                            continue;
                        }
                        let span_u64 = u64::from(end) - u64::from(start) + 1;
                        if span_u64 > config.max_bfrange_span() as u64 {
                            return Err(PdfError::LimitExceeded {
                                kind: LimitKind::CmapRangeSpan,
                                limit: config.max_bfrange_span(),
                            });
                        }

                        match tokens.get(2) {
                            Some(CMapToken::Hex(dst_start_hex)) => {
                                let units = parse_utf16_units(dst_start_hex);
                                if units.len() > 128 {
                                    return Err(PdfError::LimitExceeded {
                                        kind: LimitKind::CmapTargetBytes,
                                        limit: 256,
                                    });
                                }
                                crate::budget::charge(
                                    &mut mappings,
                                    1,
                                    config.max_cmap_entries(),
                                    LimitKind::CmapEntries,
                                )?;
                                cmap.ranges.push((start, end, units));
                                advance(&mut tokens, 3);
                            }
                            Some(CMapToken::ArrayStart) => {
                                advance(&mut tokens, 3);
                                let mut offset = 0u64;
                                while !tokens.is_empty() {
                                    match tokens[0] {
                                        CMapToken::ArrayEnd => {
                                            advance(&mut tokens, 1);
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
                                            advance(&mut tokens, 1);
                                        }
                                        _ => {
                                            advance(&mut tokens, 1);
                                        }
                                    }
                                }
                            }
                            _ => {
                                advance(&mut tokens, 2);
                            }
                        }
                    }
                }
                _ => {
                    advance(&mut tokens, 1);
                }
            }
        }

        cmap.normalize_ranges();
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

fn tokenize_cmap(input: &[u8]) -> impl Iterator<Item = CMapToken<'_>> {
    let mut pos = 0usize;

    std::iter::from_fn(move || {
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
                let token = CMapToken::Hex(&input[start..pos]);
                if pos < input.len() {
                    pos += 1;
                }
                return Some(token);
            }
            if b == b'[' {
                pos += 1;
                return Some(CMapToken::ArrayStart);
            }
            if b == b']' {
                pos += 1;
                return Some(CMapToken::ArrayEnd);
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
                return Some(CMapToken::Keyword(&input[start..pos]));
            } else {
                pos += 1;
            }
        }

        None
    })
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

fn normalize<T>(src: Vec<(u32, u32, T)>, offset: impl Fn(&T, u32) -> T) -> Vec<(u32, u32, T)> {
    if src.windows(2).all(|pair| pair[0].1 < pair[1].0) {
        return src;
    }
    let mut events = Vec::with_capacity(src.len() * 2);
    for (i, (lo, hi, _)) in src.iter().enumerate() {
        events.push((u64::from(*lo), Some(i)));
        events.push((u64::from(*hi) + 1, None));
    }
    events.sort_unstable();
    let mut active = std::collections::BinaryHeap::new();
    let mut out = Vec::with_capacity(src.len());
    for pair in events.windows(2) {
        let (at, index) = pair[0];
        if let Some(i) = index {
            active.push(i)
        }
        if at == pair[1].0 {
            continue;
        }
        while active.peek().is_some_and(|&i| u64::from(src[i].1) < at) {
            active.pop();
        }
        if let Some(&i) = active.peek() {
            let (start, _, units) = &src[i];
            let lo = u32::try_from(at).unwrap_or(u32::MAX);
            let hi = u32::try_from(pair[1].0 - 1).unwrap_or(u32::MAX);
            let base = offset(units, lo - start);
            out.push((lo, hi, base));
        }
    }
    out
}
