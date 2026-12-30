//! Iterative, stack-safe PDF object and dictionary lexer per ISO 32000-1 §7.2–§7.3.

use crate::date::PdfDate;
use crate::element::{Element, Header, ObjectId};
use crate::error::PdfError;

/// Returns `true` if `b` is a standard PDF white-space character (ISO 32000-1 Table 1).
#[must_use]
pub const fn is_pdf_whitespace(b: u8) -> bool {
    matches!(b, 0x00 | b'\t' | b'\n' | 0x0C | b'\r' | b' ')
}

/// Returns `true` if `b` is a PDF delimiter character (ISO 32000-1 Table 2).
#[must_use]
pub const fn is_pdf_delimiter(b: u8) -> bool {
    matches!(
        b,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

/// Advances `pos` past any PDF whitespace and `%...` comments iteratively (never recursive).
pub fn skip_ws_and_comments(input: &[u8], pos: &mut usize) {
    while *pos < input.len() {
        let b = input[*pos];
        if is_pdf_whitespace(b) {
            *pos += 1;
        } else if b == b'%' {
            *pos += 1;
            while *pos < input.len() && input[*pos] != b'\n' && input[*pos] != b'\r' {
                *pos += 1;
            }
        } else {
            break;
        }
    }
}

/// Decodes `#XX` hexadecimal byte escapes inside a PDF name (ISO 32000-1 §7.3.5).
#[must_use]
pub fn decode_name_entities(raw: &[u8]) -> String {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'#'
            && let (Some(&h1), Some(&h2)) = (raw.get(i + 1), raw.get(i + 2))
            && let (Some(n1), Some(n2)) = (hex_nibble(h1), hex_nibble(h2))
        {
            out.push((n1 << 4) | n2);
            i += 3;
            continue;
        }
        out.push(raw[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Unescapes a PDF literal string body (without outer `(` and `)`) in a single linear pass
/// per ISO 32000-1 §7.3.4.2 Table 3.
#[must_use]
pub fn unescape_literal_string(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let b = raw[i];
        if b == b'\\' {
            i += 1;
            let Some(&next) = raw.get(i) else {
                break;
            };
            match next {
                b'n' => {
                    out.push(b'\n');
                    i += 1;
                }
                b'r' => {
                    out.push(b'\r');
                    i += 1;
                }
                b't' => {
                    out.push(b'\t');
                    i += 1;
                }
                b'b' => {
                    out.push(0x08);
                    i += 1;
                }
                b'f' => {
                    out.push(0x0C);
                    i += 1;
                }
                b'(' | b')' | b'\\' => {
                    out.push(next);
                    i += 1;
                }
                b'\r' => {
                    i += 1;
                    if raw.get(i) == Some(&b'\n') {
                        i += 1;
                    }
                }
                b'\n' => {
                    i += 1;
                }
                b'0'..=b'7' => {
                    let mut val: u16 = u16::from(next - b'0');
                    i += 1;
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
                other => {
                    // ISO 32000-1 §7.3.4.2: unknown escape ignores the backslash.
                    out.push(other);
                    i += 1;
                }
            }
        } else if b == b'\r' {
            // ISO 32000-1 §7.3.4.2: unescaped CR or CRLF becomes LF.
            out.push(b'\n');
            i += 1;
            if raw.get(i) == Some(&b'\n') {
                i += 1;
            }
        } else {
            out.push(b);
            i += 1;
        }
    }
    out
}

/// Decodes raw bytes that start with UTF-16BE BOM (`0xFE 0xFF`) into UTF-8 bytes;
/// otherwise returns `bytes` unchanged.
#[must_use]
pub fn decode_utf16be_if_bom(bytes: &[u8]) -> Vec<u8> {
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        decode_utf16be_units(rest).into_bytes()
    } else {
        bytes.to_vec()
    }
}

/// Decodes big-endian UTF-16 code units into a UTF-8 `String` (replacing invalid surrogates with
/// U+FFFD and never panicking on odd trailing bytes).
#[must_use]
pub fn decode_utf16be_units(bytes: &[u8]) -> String {
    let mut units = Vec::with_capacity(bytes.len() / 2);
    let mut i = 0;
    while i + 1 < bytes.len() {
        units.push(u16::from_be_bytes([bytes[i], bytes[i + 1]]));
        i += 2;
    }
    char::decode_utf16(units)
        .map(|r| r.unwrap_or('\u{FFFD}'))
        .collect()
}

/// Scans a balanced PDF literal string `(...)` starting at `input[pos] == b'('`.
/// Returns `(raw_inner_slice, new_pos)` where `new_pos` points just past the closing `)`.
pub fn scan_literal_string(input: &[u8], pos: usize) -> Option<(&[u8], usize)> {
    if input.get(pos) != Some(&b'(') {
        return None;
    }
    let start = pos + 1;
    let mut i = start;
    let mut depth = 1usize;
    while i < input.len() {
        match input[i] {
            b'\\' => {
                // Skip escaped byte.
                i = i.saturating_add(2);
            }
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&input[start..i], i + 1));
                }
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }
    None
}

/// Scans a PDF hex string `<...>` starting at `input[pos] == b'<'` (not `<<`).
/// Returns `(inner_slice, new_pos)` pointing just past `>`.
pub fn scan_hex_string(input: &[u8], pos: usize) -> Option<(&[u8], usize)> {
    if input.get(pos) != Some(&b'<') || input.get(pos + 1) == Some(&b'<') {
        return None;
    }
    let start = pos + 1;
    let mut i = start;
    while i < input.len() {
        if input[i] == b'>' {
            return Some((&input[start..i], i + 1));
        }
        i += 1;
    }
    None
}

/// Decodes a PDF hex string body (between `<` and `>`) into an [`Element`] (`Date` or `String`).
///
/// Follows ISO 32000-1 §7.3.4.3 and `ElementHexa` rules: ignores whitespace, decodes UTF-16BE
/// when prefixed by `FEFF` or `00` (4-hex-digit UTF-16 units), else decodes byte pairs.
#[must_use]
pub fn decode_hex_string_bytes(inner: &[u8]) -> Vec<u8> {
    let hex_digits: Vec<u8> = inner.iter().copied().filter(|b| b.is_ascii_hexdigit()).collect();

    if hex_digits.is_empty() {
        return Vec::new();
    }

    // Decode into raw bytes (pad trailing 0 nibble if odd per ISO 32000-1 §7.3.4.3).
    let mut raw = Vec::with_capacity(hex_digits.len().div_ceil(2));
    let mut i = 0;
    while i < hex_digits.len() {
        let hi = hex_nibble(hex_digits[i]).unwrap_or(0);
        let lo = hex_digits.get(i + 1).and_then(|&b| hex_nibble(b)).unwrap_or(0);
        raw.push((hi << 4) | lo);
        i += 2;
    }

    // UTF-16BE BOM (`FEFF`) or leading `00` 16-bit encoding (when even byte count >= 2).
    if let Some(rest) = raw.strip_prefix(&[0xFE, 0xFF]) {
        return decode_utf16be_units(rest).into_bytes();
    }
    if raw.len() >= 2 && raw.len().is_multiple_of(2) && raw[0] == 0x00 {
        return decode_utf16be_units(&raw).into_bytes();
    }

    raw
}

/// Parses a single [`Element::Date`] from a literal or hex string at the start of `input`.
///
/// PHP equivalent: `ElementDate::parse`.
#[must_use]
pub fn parse_date_element(input: &[u8]) -> Option<(Element, usize)> {
    let mut pos = 0;
    skip_ws_and_comments(input, &mut pos);
    let (decoded, end) = if input.get(pos) == Some(&b'(') {
        let (inner, end) = scan_literal_string(input, pos)?;
        let bytes = decode_utf16be_if_bom(&unescape_literal_string(inner));
        (bytes, end)
    } else if input.get(pos) == Some(&b'<') && input.get(pos + 1) != Some(&b'<') {
        let (inner, end) = scan_hex_string(input, pos)?;
        (decode_hex_string_bytes(inner), end)
    } else {
        return None;
    };
    let s = std::str::from_utf8(&decoded).ok()?;
    let date = PdfDate::parse(s)?;
    Some((Element::Date(date), end))
}

/// Parses a literal string `(...)` at the start of `input`.
///
/// PHP equivalent: `ElementString::parse`.
#[must_use]
pub fn parse_string_element(input: &[u8]) -> Option<(Element, usize)> {
    let mut pos = 0;
    skip_ws_and_comments(input, &mut pos);
    let (inner, end) = scan_literal_string(input, pos)?;
    let bytes = decode_utf16be_if_bom(&unescape_literal_string(inner));
    Some((Element::String(bytes), end))
}

/// Parses a hex string `<...>` at the start of `input`.
///
/// PHP equivalent: `ElementHexa::parse`.
#[must_use]
pub fn parse_hexa_element(input: &[u8]) -> Option<(Element, usize)> {
    let mut pos = 0;
    skip_ws_and_comments(input, &mut pos);
    let (inner, end) = scan_hex_string(input, pos)?;
    let bytes = decode_hex_string_bytes(inner);
    Some((Element::String(bytes), end))
}

/// Parses a PDF name `/...` at the start of `input`.
///
/// PHP equivalent: `ElementName::parse`.
#[must_use]
pub fn parse_name_element(input: &[u8]) -> Option<(Element, usize)> {
    let mut pos = 0;
    skip_ws_and_comments(input, &mut pos);
    if input.get(pos) != Some(&b'/') {
        return None;
    }
    let start = pos + 1;
    let mut end = start;
    while end < input.len() && !is_pdf_whitespace(input[end]) && !is_pdf_delimiter(input[end]) {
        end += 1;
    }
    let name = decode_name_entities(&input[start..end]);
    Some((Element::Name(name), end))
}

/// Parses a PDF numeric element at the start of `input`.
///
/// PHP equivalent: `ElementNumeric::parse`.
#[must_use]
pub fn parse_numeric_element(input: &[u8]) -> Option<(Element, usize)> {
    let mut pos = 0;
    skip_ws_and_comments(input, &mut pos);
    let (val, end) = scan_number(input, pos)?;
    Some((Element::Numeric(val), end))
}

/// Parses a PDF boolean (`true` / `false`, case-insensitive) at the start of `input`.
///
/// PHP equivalent: `ElementBoolean::parse`.
#[must_use]
pub fn parse_boolean_element(input: &[u8]) -> Option<(Element, usize)> {
    let mut pos = 0;
    skip_ws_and_comments(input, &mut pos);
    let (tok, end) = scan_keyword(input, pos)?;
    if tok.eq_ignore_ascii_case(b"true") {
        Some((Element::Boolean(true), end))
    } else if tok.eq_ignore_ascii_case(b"false") {
        Some((Element::Boolean(false), end))
    } else {
        None
    }
}

/// Parses a PDF `null` at the start of `input`.
///
/// PHP equivalent: `ElementNull::parse`.
#[must_use]
pub fn parse_null_element(input: &[u8]) -> Option<(Element, usize)> {
    let mut pos = 0;
    skip_ws_and_comments(input, &mut pos);
    let (tok, end) = scan_keyword(input, pos)?;
    if tok.eq_ignore_ascii_case(b"null") {
        Some((Element::Null, end))
    } else {
        None
    }
}

/// Parses an indirect reference `N G R` at the start of `input`.
///
/// PHP equivalent: `ElementXRef::parse`.
#[must_use]
pub fn parse_xref_element(input: &[u8]) -> Option<(Element, usize)> {
    let mut pos = 0;
    skip_ws_and_comments(input, &mut pos);
    let (id, end) = scan_xref(input, pos)?;
    Some((Element::XRef(id), end))
}

/// Parses a PDF array `[...]` iteratively using a heap-allocated stack bounded by
/// `max_nesting_depth`.
///
/// PHP equivalent: `ElementArray::parse`.
#[must_use]
pub fn parse_array_element(input: &[u8], max_nesting_depth: usize) -> Option<(Element, usize)> {
    let mut pos = 0;
    skip_ws_and_comments(input, &mut pos);
    if input.get(pos) != Some(&b'[') {
        return None;
    }
    let (el, end) = parse_element_at(input, pos, max_nesting_depth)?;
    match el {
        Element::Array(_) => Some((el, end)),
        _ => None,
    }
}

/// Parses an inline PDF dictionary `<< ... >>` iteratively using a heap-allocated stack bounded
/// by `max_nesting_depth`.
///
/// PHP equivalent: `ElementStruct::parse` / `Header::parse`.
pub fn parse_header(input: &[u8], max_nesting_depth: usize) -> Result<(Header, usize), PdfError> {
    header_counted(input, max_nesting_depth, &mut ValueCounter::new(1_750_000))
}
pub(crate) fn header_counted(
    input: &[u8],
    max_nesting_depth: usize,
    count: &mut ValueCounter,
) -> Result<(Header, usize), PdfError> {
    let mut pos = 0;
    skip_ws_and_comments(input, &mut pos);
    if input.get(pos..pos + 2) == Some(b"<<") {
        let (mut el, end) = element_counted(input, pos, max_nesting_depth, count)
            .ok_or_else(|| PdfError::InvalidDictionary("Malformed dictionary".to_owned()))?;
        el.take_dict()
            .map(|h| (h, end))
            .ok_or_else(|| PdfError::InvalidDictionary("Expected dictionary".to_owned()))
    } else if input.get(pos) == Some(&b'[') {
        // Array-backed header (e.g., indirect object whose body is an array).
        let (mut el, end) = element_counted(input, pos, max_nesting_depth, count)
            .ok_or_else(|| PdfError::InvalidDictionary("Malformed array header".to_owned()))?;
        let items = el
            .take_array()
            .ok_or_else(|| PdfError::InvalidDictionary("Expected array".to_owned()))?;
        let entries = items
            .into_iter()
            .enumerate()
            .map(|(idx, item)| (idx.to_string(), item))
            .collect();
        Ok((Header::from_entries(entries), end))
    } else {
        Err(PdfError::InvalidDictionary(
            "Expected '<<' or '[' at start of header".to_owned(),
        ))
    }
}

/// Parses any single PDF element at `start_pos` iteratively (zero recursion on nested arrays or
/// dictionaries).
///
/// Containers deeper than `max_nesting_depth` are skipped cleanly and replaced with an empty
/// array/dictionary so surrounding tokens stay balanced.
#[must_use]
pub fn parse_element_at(
    input: &[u8],
    start_pos: usize,
    max_nesting_depth: usize,
) -> Option<(Element, usize)> {
    element_counted(
        input,
        start_pos,
        max_nesting_depth,
        &mut ValueCounter::new(1_750_000),
    )
}
pub(crate) struct ValueCounter {
    scanned: usize,
    used: usize,
    limit: usize,
}
impl ValueCounter {
    pub fn scan(&mut self, n: usize) -> Result<(), crate::PdfError> {
        crate::budget::charge(&mut self.scanned, n, 256 << 20, crate::LimitKind::XRefScanBytes)
    }
    pub fn new(limit: usize) -> Self {
        Self {
            scanned: 0,
            used: 0,
            limit,
        }
    }
    pub fn check(&self) -> Result<(), crate::PdfError> {
        if self.used > self.limit {
            return Err(crate::PdfError::LimitExceeded {
                kind: crate::LimitKind::Values,
                limit: self.limit,
            });
        }
        Ok(())
    }
}
pub(crate) fn element_counted(
    input: &[u8],
    start_pos: usize,
    max_nesting_depth: usize,
    count: &mut ValueCounter,
) -> Option<(Element, usize)> {
    enum Frame {
        Array(Vec<Element>),
        Dict {
            entries: Vec<(String, Element)>,
            index: std::collections::HashMap<String, usize>,
            pending_key: Option<String>,
        },
    }

    let mut pos = start_pos;
    skip_ws_and_comments(input, &mut pos);
    if pos >= input.len() {
        return None;
    }

    let mut stack: Vec<Frame> = Vec::new();
    let mut result: Option<Element> = None;

    loop {
        skip_ws_and_comments(input, &mut pos);

        // If we have a completed value, deliver it to the top frame or finish.
        if let Some(mut val) = result.take() {
            let Some(frame) = stack.last_mut() else {
                return Some((val, pos));
            };
            match frame {
                Frame::Array(items) => items.push(val),
                Frame::Dict {
                    entries,
                    pending_key,
                    index,
                } => {
                    if let Some(key) = pending_key.take() {
                        if let Some(&slot) = index.get(&key) {
                            entries[slot].1 = val;
                        } else {
                            index.insert(key.clone(), entries.len());
                            entries.push((key, val));
                        }
                    } else if let Some(name) = val.take_name() {
                        *pending_key = Some(name);
                    }
                    // Ignore stray non-name keys in malformed dictionaries.
                }
            }
            continue;
        }

        if pos >= input.len() {
            // Unclosed containers: close them gracefully instead of panicking.
            if let Some(frame) = stack.pop() {
                result = Some(finish_frame(frame));
                continue;
            }
            return None;
        }

        // Check for closing delimiters of the active container.
        if let Some(frame) = stack.last() {
            match frame {
                Frame::Array(_) if input[pos] == b']' => {
                    pos += 1;
                    if let Some(popped) = stack.pop() {
                        result = Some(finish_frame(popped));
                    }
                    continue;
                }
                Frame::Dict { .. } if input.get(pos..pos + 2) == Some(b">>") => {
                    pos += 2;
                    if let Some(popped) = stack.pop() {
                        result = Some(finish_frame(popped));
                    }
                    continue;
                }
                _ => {}
            }
        }

        // A dictionary key and its value make one entry.
        if !(input[pos] == b'/'
            && matches!(
                stack.last(),
                Some(Frame::Dict {
                    pending_key: None,
                    ..
                })
            ))
        {
            count.used += 1;
            if count.used > count.limit {
                return None;
            }
        }
        // Open nested array `[`.
        if input[pos] == b'[' {
            if stack.len() >= max_nesting_depth {
                pos = skip_balanced_container(input, pos);
                result = Some(Element::Array(Vec::new()));
            } else {
                pos += 1;
                stack.push(Frame::Array(Vec::new()));
            }
            continue;
        }

        // Open nested dictionary `<<`.
        if input.get(pos..pos + 2) == Some(b"<<") {
            if stack.len() >= max_nesting_depth {
                pos = skip_balanced_container(input, pos);
                result = Some(Element::Dict(Header::new()));
            } else {
                pos += 2;
                stack.push(Frame::Dict {
                    entries: Vec::new(),
                    index: Default::default(),
                    pending_key: None,
                });
            }
            continue;
        }

        // Parse a scalar element.
        if let Some((el, next_pos)) = parse_scalar_at(input, pos) {
            pos = next_pos;
            result = Some(el);
            continue;
        }

        // Unexpected token inside a container: if we are inside a container, skip one byte or
        // break out on `endobj`/`stream`.
        if stack.is_empty() {
            return None;
        }
        if input.get(pos..pos + 6) == Some(b"endobj") || input.get(pos..pos + 6) == Some(b"stream") {
            if let Some(popped) = stack.pop() {
                result = Some(finish_frame(popped));
                continue;
            }
            return None;
        }
        if matches!(input[pos], b'(' | b'<') {
            return None;
        }
        pos += 1;
        while pos < input.len() && !is_pdf_whitespace(input[pos]) && !is_pdf_delimiter(input[pos]) {
            pos += 1;
        }
    }

    fn finish_frame(frame: Frame) -> Element {
        match frame {
            Frame::Array(items) => Element::Array(items),
            Frame::Dict {
                mut entries,
                pending_key,
                ..
            } => {
                if let Some(key) = pending_key {
                    entries.push((key, Element::Null));
                }
                Element::Dict(Header::from_entries(entries))
            }
        }
    }
}

fn parse_scalar_at(input: &[u8], pos: usize) -> Option<(Element, usize)> {
    let &b = input.get(pos)?;
    match b {
        b'/' => {
            let start = pos + 1;
            let mut end = start;
            while end < input.len() && !is_pdf_whitespace(input[end]) && !is_pdf_delimiter(input[end]) {
                end += 1;
            }
            Some((Element::Name(decode_name_entities(&input[start..end])), end))
        }
        b'(' => {
            let (inner, end) = scan_literal_string(input, pos)?;
            let bytes = decode_utf16be_if_bom(&unescape_literal_string(inner));
            if let Ok(s) = std::str::from_utf8(&bytes)
                && let Some(date) = PdfDate::parse(s)
            {
                return Some((Element::Date(date), end));
            }
            Some((Element::String(bytes), end))
        }
        b'<' if input.get(pos + 1) != Some(&b'<') => {
            let (inner, end) = scan_hex_string(input, pos)?;
            let bytes = decode_hex_string_bytes(inner);
            if let Ok(s) = std::str::from_utf8(&bytes)
                && let Some(date) = PdfDate::parse(s)
            {
                return Some((Element::Date(date), end));
            }
            Some((Element::String(bytes), end))
        }
        b'+' | b'-' | b'.' | b'0'..=b'9' => {
            if b.is_ascii_digit()
                && let Some((id, end)) = scan_xref(input, pos)
            {
                return Some((Element::XRef(id), end));
            }
            let (val, end) = scan_number(input, pos)?;
            Some((Element::Numeric(val), end))
        }
        _ => {
            let (tok, end) = scan_keyword(input, pos)?;
            if tok.eq_ignore_ascii_case(b"true") {
                Some((Element::Boolean(true), end))
            } else if tok.eq_ignore_ascii_case(b"false") {
                Some((Element::Boolean(false), end))
            } else if tok.eq_ignore_ascii_case(b"null") {
                Some((Element::Null, end))
            } else {
                None
            }
        }
    }
}

/// Iteratively skips a `[...]` or `<<...>>` container starting at `pos`, respecting literal
/// strings, hex strings, and comments.
fn skip_balanced_container(input: &[u8], start_pos: usize) -> usize {
    let mut pos = start_pos;
    let mut depth = 0usize;

    while pos < input.len() {
        let b = input[pos];
        if b == b'%' {
            pos += 1;
            while pos < input.len() && input[pos] != b'\n' && input[pos] != b'\r' {
                pos += 1;
            }
            continue;
        }
        if b == b'(' {
            if let Some((_, next)) = scan_literal_string(input, pos) {
                pos = next;
                continue;
            }
            return input.len();
        }
        if b == b'<' && input.get(pos + 1) == Some(&b'<') {
            depth += 1;
            pos += 2;
            continue;
        }
        if b == b'>' && input.get(pos + 1) == Some(&b'>') {
            depth = depth.saturating_sub(1);
            pos += 2;
            if depth == 0 {
                return pos;
            }
            continue;
        }
        if b == b'<' {
            if let Some((_, next)) = scan_hex_string(input, pos) {
                pos = next;
                continue;
            }
            return input.len();
        }
        if b == b'[' {
            depth += 1;
            pos += 1;
            continue;
        }
        if b == b']' {
            depth = depth.saturating_sub(1);
            pos += 1;
            if depth == 0 {
                return pos;
            }
            continue;
        }
        pos += 1;
    }

    pos
}

fn scan_xref(input: &[u8], start: usize) -> Option<(ObjectId, usize)> {
    let (num, mut pos) = scan_u32(input, start)?;
    if pos >= input.len() || !is_pdf_whitespace(input[pos]) {
        return None;
    }
    skip_ws_and_comments(input, &mut pos);
    let (gen_u32, mut pos2) = scan_u32(input, pos)?;
    let generation = u16::try_from(gen_u32).ok()?;
    if pos2 >= input.len() || !is_pdf_whitespace(input[pos2]) {
        return None;
    }
    skip_ws_and_comments(input, &mut pos2);
    if input.get(pos2) != Some(&b'R') {
        return None;
    }
    let after_r = pos2 + 1;
    if let Some(&next) = input.get(after_r)
        && !is_pdf_whitespace(next)
        && !is_pdf_delimiter(next)
    {
        return None;
    }
    Some((ObjectId::new(num, generation), after_r))
}

fn scan_u32(input: &[u8], start: usize) -> Option<(u32, usize)> {
    let mut end = start;
    while end < input.len() && input[end].is_ascii_digit() {
        end += 1;
    }
    if end == start {
        return None;
    }
    let s = std::str::from_utf8(&input[start..end]).ok()?;
    let val = s.parse::<u32>().ok()?;
    Some((val, end))
}

fn scan_number(input: &[u8], start: usize) -> Option<(f64, usize)> {
    let mut end = start;
    if matches!(input.get(end), Some(b'+' | b'-')) {
        end += 1;
    }
    let mut has_digit = false;
    while end < input.len() && input[end].is_ascii_digit() {
        has_digit = true;
        end += 1;
    }
    if input.get(end) == Some(&b'.') {
        end += 1;
        while end < input.len() && input[end].is_ascii_digit() {
            has_digit = true;
            end += 1;
        }
    }
    if !has_digit {
        return None;
    }
    // Ensure number is bounded by whitespace, delimiter, or EOF.
    if let Some(&next) = input.get(end)
        && !is_pdf_whitespace(next)
        && !is_pdf_delimiter(next)
    {
        return None;
    }
    let s = std::str::from_utf8(&input[start..end]).ok()?;
    let val = s.parse::<f64>().ok()?;
    if !val.is_finite() {
        return None;
    }
    Some((val, end))
}

fn scan_keyword(input: &[u8], start: usize) -> Option<(&[u8], usize)> {
    let mut end = start;
    while end < input.len() && !is_pdf_whitespace(input[end]) && !is_pdf_delimiter(input[end]) {
        end += 1;
    }
    if end == start {
        return None;
    }
    Some((&input[start..end], end))
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}
