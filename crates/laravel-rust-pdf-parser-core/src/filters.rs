//! PDF stream filter decoders and PNG/TIFF predictors per ISO 32000-1 §7.4.
//!
//! PHP equivalent: `Smalot\PdfParser\RawData\FilterHelper`.

use std::io::Read;

use flate2::read::{DeflateDecoder, ZlibDecoder};

use crate::error::{LimitKind, PdfError};

/// The five stream filters implemented by this crate.
///
/// PHP equivalent: `FilterHelper::getAvailableFilters()`.
pub const AVAILABLE_FILTERS: &[&str] = &[
    "ASCIIHexDecode",
    "ASCII85Decode",
    "LZWDecode",
    "FlateDecode",
    "RunLengthDecode",
];

/// Known PDF stream filters that are intentionally not implemented.
const UNIMPLEMENTED_FILTERS: &[&str] = &["CCITTFaxDecode", "JBIG2Decode", "DCTDecode", "JPXDecode", "Crypt"];

/// Optional `/DecodeParms` settings for `FlateDecode` and `LZWDecode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeParams {
    /// Predictor algorithm (`1` = none, `2` = TIFF, `10`–`14` = PNG). Default `1`.
    pub predictor: u32,
    /// Number of color components per sample. Default `1`.
    pub colors: u32,
    /// Bits per component. Default `8`.
    pub bits_per_component: u32,
    /// Number of samples per row. Default `1`.
    pub columns: usize,
    /// LZW early code-length change (`1` = early change, default in PDF; `0` = late change).
    pub early_change: u8,
}

impl Default for DecodeParams {
    fn default() -> Self {
        Self {
            predictor: 1,
            colors: 1,
            bits_per_component: 8,
            columns: 1,
            early_change: 1,
        }
    }
}

/// Helper for querying and running PDF stream filters.
///
/// PHP equivalent: `Smalot\PdfParser\RawData\FilterHelper`.
///
/// ```
/// use laravel_rust_pdf_parser_core::FilterHelper;
///
/// let decoded = FilterHelper::decode_filter("ASCIIHexDecode", b"48 69>", 1024)?;
/// assert_eq!(decoded, b"Hi");
/// # Ok::<(), laravel_rust_pdf_parser_core::PdfError>(())
/// ```
#[derive(Clone, Copy, Debug, Default)]
pub struct FilterHelper;

impl FilterHelper {
    /// Lists the names of all implemented PDF stream filters.
    ///
    /// PHP equivalent: `FilterHelper::getAvailableFilters()`.
    #[must_use]
    pub fn available_filters() -> &'static [&'static str] {
        AVAILABLE_FILTERS
    }

    /// Returns `true` if `filter` is a known unimplemented PDF filter
    /// (`DCTDecode`, `JPXDecode`, `CCITTFaxDecode`, `JBIG2Decode`, `Crypt`).
    #[must_use]
    pub fn is_unimplemented_filter(filter: &str) -> bool {
        let normalized = normalize_filter_name(filter);
        UNIMPLEMENTED_FILTERS.contains(&normalized)
    }

    /// Returns `true` if `filter` is one of the 5 implemented decoders.
    #[must_use]
    pub fn is_available_filter(filter: &str) -> bool {
        let normalized = normalize_filter_name(filter);
        AVAILABLE_FILTERS.contains(&normalized)
    }

    /// Decodes `data` with the named PDF stream filter, enforcing `decode_memory_limit`
    /// (`0` means unlimited).
    ///
    /// PHP equivalent: `FilterHelper::decodeFilter(string $filter, string $data, int $decodeMemoryLimit = 0)`.
    pub fn decode_filter(filter: &str, data: &[u8], decode_memory_limit: usize) -> Result<Vec<u8>, PdfError> {
        Self::decode_filter_with_params(filter, data, decode_memory_limit, None)
    }

    /// Decodes `data` with the named PDF stream filter and optional `/DecodeParms`, enforcing
    /// `decode_memory_limit` (`0` means unlimited).
    pub fn decode_filter_with_params(
        filter: &str,
        data: &[u8],
        decode_memory_limit: usize,
        params: Option<DecodeParams>,
    ) -> Result<Vec<u8>, PdfError> {
        Self::counted_filter_with_params(
            filter,
            data,
            decode_memory_limit,
            params,
            &mut 0,
            &mut InputBudget::default(),
        )
    }
    pub(crate) fn counted_filter_with_params(
        filter: &str,
        data: &[u8],
        decode_memory_limit: usize,
        params: Option<DecodeParams>,
        attempted: &mut usize,
        input: &mut InputBudget,
    ) -> Result<Vec<u8>, PdfError> {
        let normalized = normalize_filter_name(filter);
        let decoded = match normalized {
            "ASCIIHexDecode" => counted_ascii_hex(data, decode_memory_limit, attempted)?,
            "ASCII85Decode" => counted_ascii85(data, decode_memory_limit, attempted)?,
            "LZWDecode" => {
                let early = params.map_or(1, |p| p.early_change);
                counted_lzw(data, decode_memory_limit, early, attempted)?
            }
            "FlateDecode" => counted_flate(data, decode_memory_limit, attempted, input)?,
            "RunLengthDecode" => counted_run_length(data, decode_memory_limit, attempted)?,
            name if UNIMPLEMENTED_FILTERS.contains(&name) => {
                return Err(PdfError::UnsupportedFilter(name.to_owned()));
            }
            _ => {
                if decode_memory_limit > 0 && data.len() > decode_memory_limit {
                    return Err(PdfError::LimitExceeded {
                        kind: LimitKind::DecodeMemory,
                        limit: decode_memory_limit,
                    });
                }
                return Ok(data.to_vec());
            }
        };

        if let Some(p) = params
            && p.predictor > 1
            && matches!(normalized, "FlateDecode" | "LZWDecode")
        {
            let output = decode_predictor(&decoded, p, decode_memory_limit)?;
            *attempted = attempted.saturating_add(output.len());
            return Ok(output);
        }

        Ok(decoded)
    }
}

/// Maps ISO 32000-1 abbreviated inline filter names to their canonical names.
fn normalize_filter_name(name: &str) -> &str {
    let trimmed = name.trim_start_matches('/');
    match trimmed {
        "AHx" => "ASCIIHexDecode",
        "A85" => "ASCII85Decode",
        "LZW" => "LZWDecode",
        "Fl" => "FlateDecode",
        "RL" => "RunLengthDecode",
        "CCF" => "CCITTFaxDecode",
        "DCT" => "DCTDecode",
        other => other,
    }
}

/// Reads from a streaming decoder into a buffer while enforcing `limit` (`0` = unlimited).
fn read_bounded<R: Read>(
    mut reader: R,
    limit: usize,
    attempted: &mut usize,
) -> Result<Vec<u8>, std::io::Error> {
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = match reader.read(&mut buf) {
            Err(e) if !out.is_empty() && e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            result => result?,
        };
        if n == 0 {
            break;
        }
        *attempted = attempted.saturating_add(n);
        let next_len = *attempted;
        if limit > 0 && next_len > limit {
            return Err(std::io::Error::new(
                std::io::ErrorKind::FileTooLarge,
                "decode memory limit exceeded",
            ));
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}

/// Decodes a `FlateDecode` stream (RFC 1950 zlib, with in-memory RFC 1951 raw deflate fallback).
///
/// PHP equivalent: `FilterHelper::decodeFilterFlateDecode`.
pub fn decode_flate(data: &[u8], limit: usize) -> Result<Vec<u8>, PdfError> {
    counted_flate(data, limit, &mut 0, &mut InputBudget::default())
}
#[derive(Default)]
pub(crate) struct InputBudget {
    used: usize,
    limit: usize,
}
impl InputBudget {
    pub(crate) fn new(file_size: usize) -> Self {
        Self {
            used: 0,
            limit: file_size.saturating_add(16 << 20),
        }
    }
    pub(crate) fn reserve(&mut self, len: usize) -> Result<(), PdfError> {
        if self.limit == 0 {
            return Ok(());
        }
        crate::budget::charge(&mut self.used, len, self.limit, LimitKind::TotalDecodedBytes)
    }
}
fn counted_flate(
    data: &[u8],
    limit: usize,
    attempted: &mut usize,
    input: &mut InputBudget,
) -> Result<Vec<u8>, PdfError> {
    // Strip leading/trailing whitespace only if standard decode fails on raw slice.
    if data.is_empty() {
        return Err(PdfError::FilterDecode {
            filter: "FlateDecode".to_owned(),
            message: "invalid data".to_owned(),
        });
    }

    // Attempt 1: standard zlib stream (RFC 1950).
    match read_bounded(ZlibDecoder::new(data), limit, attempted) {
        Ok(out) => return Ok(out),
        Err(err) if err.kind() == std::io::ErrorKind::FileTooLarge => {
            return Err(PdfError::LimitExceeded {
                kind: LimitKind::DecodeMemory,
                limit,
            });
        }
        Err(_) => {}
    }

    // Attempt 2: if it starts with a valid 2-byte zlib header (CMF/FLG checksum mod 31 == 0),
    // try raw DEFLATE after the 2-byte header (handles streams with bad/CRC-32 trailers).
    if data.len() > 2 && has_valid_zlib_header(data) {
        let start = if (data[1] & 0x20) != 0 && data.len() > 6 {
            6
        } else {
            2
        };
        input.reserve(data.len() - start)?;
        let raw = &data[start..];
        // A sync flush ends on a byte boundary. Complete it with a final empty block.
        let tail: &[u8] = if raw.ends_with(&[0, 0, 255, 255]) {
            &[1, 0, 0, 255, 255]
        } else {
            &[]
        };
        match read_bounded(DeflateDecoder::new(raw.chain(tail)), limit, attempted) {
            Ok(out) => return Ok(out),
            Err(err) if err.kind() == std::io::ErrorKind::FileTooLarge => {
                return Err(PdfError::LimitExceeded {
                    kind: LimitKind::DecodeMemory,
                    limit,
                });
            }
            Err(_) => {}
        }
    }

    // Attempt 3: raw DEFLATE directly from byte 0 (RFC 1951).
    input.reserve(data.len())?;
    match read_bounded(DeflateDecoder::new(data), limit, attempted) {
        Ok(out) => Ok(out),
        Err(err) if err.kind() == std::io::ErrorKind::FileTooLarge => Err(PdfError::LimitExceeded {
            kind: LimitKind::DecodeMemory,
            limit,
        }),
        Err(_) => Err(PdfError::FilterDecode {
            filter: "FlateDecode".to_owned(),
            message: "invalid data".to_owned(),
        }),
    }
}

fn has_valid_zlib_header(data: &[u8]) -> bool {
    if data.len() < 2 {
        return false;
    }
    let cmf = u16::from(data[0]);
    let flg = u16::from(data[1]);
    (cmf & 0x0F) == 8 && (cmf >> 4) <= 7 && ((cmf << 8) | flg).is_multiple_of(31)
}

/// Decodes an `ASCIIHexDecode` stream per ISO 32000-1 §7.4.2.
///
/// Odd trailing hex digits before the `>` EOD marker are padded with a trailing `0` nibble
/// (`414>` decodes to `[0x41, 0x40]`). Odd digits without `>` return a filter error.
///
/// PHP equivalent: `FilterHelper::decodeFilterASCIIHexDecode`.
pub fn decode_ascii_hex(data: &[u8], limit: usize) -> Result<Vec<u8>, PdfError> {
    counted_ascii_hex(data, limit, &mut 0)
}
pub(crate) fn counted_ascii_hex(
    data: &[u8],
    limit: usize,
    attempted: &mut usize,
) -> Result<Vec<u8>, PdfError> {
    let mut out = Vec::new();
    let mut high_nibble: Option<u8> = None;
    let mut saw_eod = false;

    for &b in data {
        if b == b'>' {
            saw_eod = true;
            break;
        }
        if is_ascii_whitespace(b) {
            continue;
        }
        let nibble = hex_nibble(b).ok_or_else(|| PdfError::FilterDecode {
            filter: "ASCIIHexDecode".to_owned(),
            message: "invalid code".to_owned(),
        })?;
        match high_nibble {
            None => high_nibble = Some(nibble),
            Some(hi) => {
                if limit > 0 && out.len() >= limit {
                    return Err(PdfError::LimitExceeded {
                        kind: LimitKind::DecodeMemory,
                        limit,
                    });
                }
                out.push((hi << 4) | nibble);
                *attempted = out.len();
                high_nibble = None;
            }
        }
    }

    if let Some(hi) = high_nibble {
        if saw_eod {
            if limit > 0 && out.len() >= limit {
                return Err(PdfError::LimitExceeded {
                    kind: LimitKind::DecodeMemory,
                    limit,
                });
            }
            out.push(hi << 4);
            *attempted = out.len();
        } else {
            return Err(PdfError::FilterDecode {
                filter: "ASCIIHexDecode".to_owned(),
                message: "invalid code".to_owned(),
            });
        }
    }

    Ok(out)
}

/// Decodes an `ASCII85Decode` stream per ISO 32000-1 §7.4.3.
///
/// Supports optional `<~` prefix, `~>` EOD, and the `z` all-zero 4-byte shortcut at group
/// position 0.
///
/// PHP equivalent: `FilterHelper::decodeFilterASCII85Decode`.
pub fn decode_ascii85(data: &[u8], limit: usize) -> Result<Vec<u8>, PdfError> {
    counted_ascii85(data, limit, &mut 0)
}
pub(crate) fn counted_ascii85(data: &[u8], limit: usize, attempted: &mut usize) -> Result<Vec<u8>, PdfError> {
    let mut slice = data;
    // Skip leading ASCII whitespace before checking optional `<~`.
    while let Some((&first, rest)) = slice.split_first() {
        if is_ascii_whitespace(first) {
            slice = rest;
        } else {
            break;
        }
    }
    if let Some(rest) = slice.strip_prefix(b"<~") {
        slice = rest;
    }

    let mut out = Vec::new();
    let mut group = [0u64; 5];
    let mut count = 0usize;
    let mut idx = 0usize;

    while idx < slice.len() {
        let b = slice[idx];
        idx += 1;

        if is_ascii_whitespace(b) {
            continue;
        }

        if b == b'~' {
            // Skip optional whitespace between `~` and `>`? ISO 32000-1 requires `~>` adjacent.
            if slice.get(idx) == Some(&b'>') {
                break;
            }
            return Err(PdfError::FilterDecode {
                filter: "ASCII85Decode".to_owned(),
                message: "invalid code".to_owned(),
            });
        }

        if b == b'z' {
            if count != 0 {
                return Err(PdfError::FilterDecode {
                    filter: "ASCII85Decode".to_owned(),
                    message: "invalid code".to_owned(),
                });
            }
            if limit > 0 && out.len().saturating_add(4) > limit {
                return Err(PdfError::LimitExceeded {
                    kind: LimitKind::DecodeMemory,
                    limit,
                });
            }
            out.extend_from_slice(&[0, 0, 0, 0]);
            *attempted = out.len();
            continue;
        }

        if !(b'!'..=b'u').contains(&b) {
            return Err(PdfError::FilterDecode {
                filter: "ASCII85Decode".to_owned(),
                message: "invalid code".to_owned(),
            });
        }

        group[count] = u64::from(b - b'!');
        count += 1;

        if count == 5 {
            let val =
                group[0] * 52_200_625 + group[1] * 614_125 + group[2] * 7_225 + group[3] * 85 + group[4];
            if val > u64::from(u32::MAX) {
                return Err(PdfError::FilterDecode {
                    filter: "ASCII85Decode".to_owned(),
                    message: "invalid code".to_owned(),
                });
            }
            if limit > 0 && out.len().saturating_add(4) > limit {
                return Err(PdfError::LimitExceeded {
                    kind: LimitKind::DecodeMemory,
                    limit,
                });
            }
            #[allow(clippy::cast_possible_truncation)]
            let bytes = (val as u32).to_be_bytes();
            out.extend_from_slice(&bytes);
            *attempted = out.len();
            count = 0;
        }
    }

    if count == 1 {
        return Err(PdfError::FilterDecode {
            filter: "ASCII85Decode".to_owned(),
            message: "invalid code".to_owned(),
        });
    }

    if count > 1 {
        for slot in group.iter_mut().skip(count) {
            *slot = 84; // 'u' - '!'
        }
        let val = group[0] * 52_200_625 + group[1] * 614_125 + group[2] * 7_225 + group[3] * 85 + group[4];
        if val > u64::from(u32::MAX) {
            return Err(PdfError::FilterDecode {
                filter: "ASCII85Decode".to_owned(),
                message: "invalid code".to_owned(),
            });
        }
        let emit = count - 1;
        if limit > 0 && out.len().saturating_add(emit) > limit {
            return Err(PdfError::LimitExceeded {
                kind: LimitKind::DecodeMemory,
                limit,
            });
        }
        #[allow(clippy::cast_possible_truncation)]
        let bytes = (val as u32).to_be_bytes();
        out.extend_from_slice(&bytes[..emit]);
        *attempted = out.len();
    }

    Ok(out)
}

/// Decodes a `RunLengthDecode` stream per ISO 32000-1 §7.4.5.
///
/// PHP equivalent: `FilterHelper::decodeFilterRunLengthDecode`.
pub fn decode_run_length(data: &[u8], limit: usize) -> Result<Vec<u8>, PdfError> {
    counted_run_length(data, limit, &mut 0)
}
pub(crate) fn counted_run_length(
    data: &[u8],
    limit: usize,
    attempted: &mut usize,
) -> Result<Vec<u8>, PdfError> {
    let mut out = Vec::new();
    let mut i = 0usize;

    while i < data.len() {
        let len_byte = data[i];
        i += 1;

        if len_byte == 128 {
            break;
        }

        if len_byte < 128 {
            let copy_len = usize::from(len_byte) + 1;
            let available = data.len().saturating_sub(i);
            let actual = copy_len.min(available);
            if limit > 0 && out.len().saturating_add(actual) > limit {
                return Err(PdfError::LimitExceeded {
                    kind: LimitKind::DecodeMemory,
                    limit,
                });
            }
            out.extend_from_slice(&data[i..i + actual]);
            *attempted = out.len();
            i += actual;
        } else {
            let Some(&repeat_byte) = data.get(i) else {
                break;
            };
            i += 1;
            let repeat_count = 257usize - usize::from(len_byte);
            if limit > 0 && out.len().saturating_add(repeat_count) > limit {
                return Err(PdfError::LimitExceeded {
                    kind: LimitKind::DecodeMemory,
                    limit,
                });
            }
            out.resize(out.len() + repeat_count, repeat_byte);
            *attempted = out.len();
        }
    }

    Ok(out)
}

/// Decodes an MSB-first `LZWDecode` stream per ISO 32000-1 §7.4.4.2.
///
/// PHP equivalent: `FilterHelper::decodeFilterLZWDecode`.
pub fn decode_lzw(data: &[u8], limit: usize, early_change: u8) -> Result<Vec<u8>, PdfError> {
    counted_lzw(data, limit, early_change, &mut 0)
}
pub(crate) fn counted_lzw(
    data: &[u8],
    limit: usize,
    early_change: u8,
    attempted: &mut usize,
) -> Result<Vec<u8>, PdfError> {
    const CLEAR_CODE: u16 = 256;
    const EOD_CODE: u16 = 257;
    const FIRST_DYNAMIC: usize = 258;
    const MAX_TABLE: usize = 4096;

    struct BitReader<'a> {
        data: &'a [u8],
        byte_pos: usize,
        bit_buf: u32,
        bits_in_buf: u8,
    }

    impl<'a> BitReader<'a> {
        fn new(data: &'a [u8]) -> Self {
            Self {
                data,
                byte_pos: 0,
                bit_buf: 0,
                bits_in_buf: 0,
            }
        }

        fn read_bits(&mut self, width: u8) -> Option<u16> {
            while self.bits_in_buf < width {
                let &next = self.data.get(self.byte_pos)?;
                self.byte_pos += 1;
                self.bit_buf = (self.bit_buf << 8) | u32::from(next);
                self.bits_in_buf += 8;
            }
            self.bits_in_buf -= width;
            let mask = (1u32 << width) - 1;
            #[allow(clippy::cast_possible_truncation)]
            Some(((self.bit_buf >> self.bits_in_buf) & mask) as u16)
        }
    }

    let early = if early_change == 0 { 0usize } else { 1usize };
    let mut reader = BitReader::new(data);
    let mut out = Vec::new();
    let mut table: Vec<Vec<u8>> = Vec::with_capacity(MAX_TABLE);
    let mut code_width: u8 = 9;
    let mut prev_entry: Option<Vec<u8>> = None;

    let reset_table = |table: &mut Vec<Vec<u8>>, code_width: &mut u8| {
        table.clear();
        for b in 0u8..=255 {
            table.push(vec![b]);
        }
        // Placeholders for CLEAR (256) and EOD (257).
        table.push(Vec::new());
        table.push(Vec::new());
        *code_width = 9;
    };

    reset_table(&mut table, &mut code_width);

    while let Some(code) = reader.read_bits(code_width) {
        if code == EOD_CODE {
            break;
        }
        if code == CLEAR_CODE {
            table.truncate(258);
            code_width = 9;
            prev_entry = None;
            continue;
        }

        let code_idx = usize::from(code);
        let entry: Vec<u8> = if code_idx < table.len() {
            if code_idx == usize::from(CLEAR_CODE) || code_idx == usize::from(EOD_CODE) {
                return Err(PdfError::FilterDecode {
                    filter: "LZWDecode".to_owned(),
                    message: "invalid code".to_owned(),
                });
            }
            table[code_idx].clone()
        } else if code_idx == table.len() {
            let Some(ref prev) = prev_entry else {
                return Err(PdfError::FilterDecode {
                    filter: "LZWDecode".to_owned(),
                    message: "invalid code".to_owned(),
                });
            };
            let Some(&first) = prev.first() else {
                return Err(PdfError::FilterDecode {
                    filter: "LZWDecode".to_owned(),
                    message: "invalid code".to_owned(),
                });
            };
            let mut next = Vec::with_capacity(prev.len() + 1);
            next.extend_from_slice(prev);
            next.push(first);
            next
        } else {
            return Err(PdfError::FilterDecode {
                filter: "LZWDecode".to_owned(),
                message: "invalid code".to_owned(),
            });
        };

        if limit > 0 && out.len().saturating_add(entry.len()) > limit {
            return Err(PdfError::LimitExceeded {
                kind: LimitKind::DecodeMemory,
                limit,
            });
        }
        out.extend_from_slice(&entry);
        *attempted = out.len();

        if let Some(ref prev) = prev_entry
            && table.len() < MAX_TABLE
            && let Some(&first) = entry.first()
        {
            let mut combined = Vec::with_capacity(prev.len() + 1);
            combined.extend_from_slice(prev);
            combined.push(first);
            table.push(combined);

            let next_len = table.len();
            if next_len >= FIRST_DYNAMIC {
                if next_len + early == 512 && code_width < 10 {
                    code_width = 10;
                } else if next_len + early == 1024 && code_width < 11 {
                    code_width = 11;
                } else if next_len + early == 2048 && code_width < 12 {
                    code_width = 12;
                }
            }
        }

        prev_entry = Some(entry);
    }

    Ok(out)
}

/// Reverses PNG (10–14) or TIFF (2) predictors per RFC 2083 §6 / ISO 32000-1 §7.4.4.4.
pub fn decode_predictor(data: &[u8], params: DecodeParams, limit: usize) -> Result<Vec<u8>, PdfError> {
    if params.predictor <= 1 {
        return Ok(data.to_vec());
    }

    let colors = usize::try_from(params.colors.max(1)).unwrap_or(1);
    let bpc = usize::try_from(params.bits_per_component.max(1)).unwrap_or(8);
    let columns = params.columns.max(1);

    // Bytes per pixel (at least 1) and bytes per row (excluding PNG filter byte).
    let bpp = colors.saturating_mul(bpc).saturating_add(7) / 8;
    let bpp = bpp.max(1);
    let row_bits = columns
        .checked_mul(colors)
        .and_then(|v| v.checked_mul(bpc))
        .ok_or_else(|| PdfError::InvalidXref("Predictor row size overflow".to_owned()))?;
    let row_bytes = row_bits.saturating_add(7) / 8;
    if row_bytes == 0 {
        return Ok(Vec::new());
    }

    if params.predictor == 2 {
        // TIFF Predictor 2 (8-bit horizontal differencing).
        if bpc != 8 {
            return Ok(data.to_vec());
        }
        if limit > 0 && data.len() > limit {
            return Err(PdfError::LimitExceeded {
                kind: LimitKind::DecodeMemory,
                limit,
            });
        }
        let mut out = data.to_vec();
        for row in out.chunks_mut(row_bytes) {
            for i in bpp..row.len() {
                row[i] = row[i].wrapping_add(row[i - bpp]);
            }
        }
        return Ok(out);
    }

    if params.predictor < 10 {
        return Err(PdfError::InvalidXref(format!(
            "Unsupported predictor: {}",
            params.predictor
        )));
    }

    let stride = row_bytes
        .checked_add(1)
        .ok_or_else(|| PdfError::InvalidXref("Predictor stride overflow".to_owned()))?;
    if limit > 0 && row_bytes > limit && data.len() > 1 {
        // If even a single row exceeds the stream limit, check whether actual payload exceeds it.
        if data.len().saturating_sub(1).min(row_bytes) > limit {
            return Err(PdfError::LimitExceeded {
                kind: LimitKind::DecodeMemory,
                limit,
            });
        }
    }
    // Never allocate row buffers larger than the actual input slice or stream limit.
    let alloc_row_bytes = row_bytes
        .min(data.len())
        .min(if limit > 0 { limit } else { usize::MAX });
    if alloc_row_bytes == 0 {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let mut prev_row = vec![0u8; alloc_row_bytes];
    let mut cur_row = vec![0u8; alloc_row_bytes];

    for chunk in data.chunks(stride) {
        let Some((&filter_type, raw)) = chunk.split_first() else {
            break;
        };
        if raw.is_empty() {
            break;
        }
        let usable = raw.len().min(alloc_row_bytes);
        if limit > 0 && out.len().saturating_add(usable) > limit {
            return Err(PdfError::LimitExceeded {
                kind: LimitKind::DecodeMemory,
                limit,
            });
        }

        cur_row.fill(0);
        match filter_type {
            0 => {
                // None
                cur_row[..usable].copy_from_slice(&raw[..usable]);
            }
            1 => {
                // Sub
                for i in 0..usable {
                    let left = if i >= bpp { cur_row[i - bpp] } else { 0 };
                    cur_row[i] = raw[i].wrapping_add(left);
                }
            }
            2 => {
                // Up
                for i in 0..usable {
                    cur_row[i] = raw[i].wrapping_add(prev_row[i]);
                }
            }
            3 => {
                // Average
                for i in 0..usable {
                    let left = if i >= bpp { u16::from(cur_row[i - bpp]) } else { 0 };
                    let up = u16::from(prev_row[i]);
                    #[allow(clippy::cast_possible_truncation)]
                    let avg = ((left + up) / 2) as u8;
                    cur_row[i] = raw[i].wrapping_add(avg);
                }
            }
            4 => {
                // Paeth (RFC 2083 §6.6)
                for i in 0..usable {
                    let left = if i >= bpp { cur_row[i - bpp] } else { 0 };
                    let up = prev_row[i];
                    let up_left = if i >= bpp { prev_row[i - bpp] } else { 0 };
                    cur_row[i] = raw[i].wrapping_add(paeth_predictor(left, up, up_left));
                }
            }
            other => {
                return Err(PdfError::InvalidXref(format!(
                    "Unknown PNG predictor filter byte: {other}"
                )));
            }
        }

        out.extend_from_slice(&cur_row[..usable]);
        prev_row.copy_from_slice(&cur_row);
    }

    Ok(out)
}

fn paeth_predictor(a: u8, b: u8, c: u8) -> u8 {
    let ai = i32::from(a);
    let bi = i32::from(b);
    let ci = i32::from(c);
    let p = ai + bi - ci;
    let pa = (p - ai).abs();
    let pb = (p - bi).abs();
    let pc = (p - ci).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

fn is_ascii_whitespace(b: u8) -> bool {
    matches!(b, 0x00 | b'\t' | b'\n' | 0x0C | b'\r' | b' ')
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
fn reader_allowance() {
    let mut used = 0;
    assert!(read_bounded(&b"abc"[..], 5, &mut used).is_ok());
    assert!(read_bounded(&b"def"[..], 5, &mut used).is_err());
}

#[test]
fn stream_input_accounting() {
    let mut budget = InputBudget::new(12);
    budget.reserve(7).unwrap();
    budget.reserve((16 << 20) + 5).unwrap();
    assert!(matches!(
        budget.reserve(1),
        Err(PdfError::LimitExceeded {
            kind: LimitKind::TotalDecodedBytes,
            ..
        })
    ));
}
