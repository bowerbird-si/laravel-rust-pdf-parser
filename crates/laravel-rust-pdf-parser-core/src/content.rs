//! PDF content stream tokenizer, text extraction engine, positional layout heuristics,
//! marked content (`/ActualText`, `/ReversedChars`), inline image skipping, Form XObject
//! invocation (`Do`), and positioned text matrix (`getDataTm` / `getTextXY`) extraction.

use std::collections::HashSet;

use crate::budget::Extraction;
use crate::config::Config;
use crate::element::ObjectId;
use crate::font::{Font, TextOperand};
use crate::lexer::{
    decode_name_entities, decode_utf16be_if_bom, is_pdf_delimiter, is_pdf_whitespace, scan_hex_string,
    scan_literal_string, unescape_literal_string,
};

/// A single parsed PDF content-stream command.
///
/// PHP equivalent: command array `['t' => ..., 'o' => ..., 'c' => ...]` returned by
/// `Page::extractRawData()`, `Page::extractDecodedRawData()`, and `Page::getDataCommands()`.
#[derive(Clone, Debug, PartialEq)]
pub struct ContentCommand {
    /// Operand kind indicator (`""`, `"/"`, `"("`, `"<"`, `"["`, `"n"`, etc.).
    pub kind: String,
    /// PDF operator name (e.g., `"Tf"`, `"Tm"`, `"Tj"`, `"TJ"`, `"BT"`, `"ET"`, `"q"`, `"Q"`, `"cm"`).
    pub operator: String,
    /// Formatted operand string (matching PHP's `'c'` field).
    pub content: String,
    /// Structured raw operands used internally for exact decoding.
    pub(crate) operands: Vec<RawOperand>,
}

/// Positioned text fragment emitted by [`crate::Page::get_data_tm`] and [`crate::Page::get_text_xy`].
///
/// PHP equivalent: `[Tm_6, text]` or `[Tm_6, text, fontId, fontSize]` entry from `Page::getDataTm()`.
#[derive(Clone, Debug, PartialEq)]
pub struct TextMatrixEntry {
    /// Effective 6-element transformation matrix `[a, b, c, d, x, y]`.
    pub matrix: [f64; 6],
    /// Decoded UTF-8 text emitted by this text-showing command.
    pub text: String,
    /// Active font resource identifier when `Config::data_tm_font_info()` is enabled.
    pub font_id: Option<String>,
    /// Active font size when `Config::data_tm_font_info()` is enabled.
    pub font_size: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum RawOperand {
    LiteralString(Vec<u8>),
    HexString(Vec<u8>),
    Name(String),
    Number(f64, String),
    Array(Vec<RawOperand>),
    Dict(Vec<u8>),
    Other(String),
}

/// Checks whether a content stream starts with binary non-text bytes before the first `(` or `ID `.
///
/// Per SPEC §3.6.1, binary streams return no text.
#[must_use]
pub fn is_binary_content_stream(stream: &[u8]) -> bool {
    let mut prefix_end = stream.len();
    for i in 0..stream.len() {
        if stream[i] == b'(' {
            prefix_end = i;
            break;
        }
        if stream[i..].starts_with(b"ID") && stream.get(i + 2).is_some_and(|&b| is_pdf_whitespace(b)) {
            prefix_end = i;
            break;
        }
    }
    let prefix = &stream[..prefix_end];
    let Ok(s) = std::str::from_utf8(prefix) else {
        return true;
    };
    for ch in s.chars() {
        let cp = u32::from(ch);
        if cp < 0x20 && !matches!(cp, 0x09 | 0x0A | 0x0D) {
            return true;
        }
        if cp == 0x7F {
            return true;
        }
    }
    false
}

/// Tokenizes a PDF content stream into structured [`ContentCommand`] items, skipping inline image
/// blocks (`BI ... ID ... EI`) safely without corrupting literal strings.
///
/// PHP equivalent: `Page::extractRawData()`.
pub fn extract_raw_commands(stream: &[u8]) -> Result<Vec<ContentCommand>, crate::PdfError> {
    extract_configured_commands(stream, &Config::default())
}
pub(crate) fn extract_configured_commands(
    stream: &[u8],
    cfg: &Config,
) -> Result<Vec<ContentCommand>, crate::PdfError> {
    let work = Extraction::new(cfg);
    let cmds = tokenize(stream, &work, true);
    work.check()?;
    Ok(cmds)
}
fn tokenize(stream: &[u8], work: &Extraction, keep_all: bool) -> Vec<ContentCommand> {
    if !Extraction::add(&work.scanned, stream.len(), work.scan_limit())
        || stream.is_empty()
        || is_binary_content_stream(stream)
    {
        return Vec::new();
    }

    let mut commands = Vec::new();
    let mut operands: Vec<RawOperand> = Vec::new();
    let mut pos = 0usize;

    let mut pending = 0;
    let mut in_text = false;
    while pos < stream.len() {
        skip_content_ws_and_comments(stream, &mut pos);
        if pos >= stream.len() {
            break;
        }

        let b = stream[pos];
        // Hold at most one path segment's coordinates until its operator is known.
        if !keep_all && !in_text && pending < 6 && matches!(b, b'+' | b'-' | b'.' | b'0'..=b'9') {
            pending += 1
        } else {
            if !keep_all && !in_text && pending == operands.len() && is_path_segment(&stream[pos..], pending)
            {
                operands.clear();
                pos += if b == b'r' { 2 } else { 1 };
                pending = 0;
                if !Extraction::add(&work.tokens, 1, work.limit()) {
                    return Vec::new();
                }
                continue;
            }
            if !Extraction::add(&work.tokens, 1 + pending, work.limit()) {
                return Vec::new();
            }
            pending = 0;
        }
        match b {
            b'(' => {
                if let Some((inner, next_pos)) = scan_literal_string(stream, pos) {
                    operands.push(RawOperand::LiteralString(inner.to_vec()));
                    pos = next_pos;
                } else {
                    break;
                }
            }
            b'<' if stream.get(pos + 1) == Some(&b'<') => {
                let end = skip_dict_literal(stream, pos);
                operands.push(RawOperand::Dict(stream[pos..end].to_vec()));
                pos = end;
            }
            b'<' => {
                if let Some((inner, next_pos)) = scan_hex_string(stream, pos) {
                    operands.push(RawOperand::HexString(inner.to_vec()));
                    pos = next_pos;
                } else {
                    break;
                }
            }
            b'[' => {
                let (arr_items, next_pos) = array_counted(stream, pos, work);
                operands.push(RawOperand::Array(arr_items));
                pos = next_pos;
            }
            b'/' => {
                let start = pos + 1;
                pos = start;
                while pos < stream.len() && !is_pdf_whitespace(stream[pos]) && !is_pdf_delimiter(stream[pos])
                {
                    pos += 1;
                }
                operands.push(RawOperand::Name(decode_name_entities(&stream[start..pos])));
            }
            b'+' | b'-' | b'.' | b'0'..=b'9' => {
                let start = pos;
                pos += 1;
                while pos < stream.len() && !is_pdf_whitespace(stream[pos]) && !is_pdf_delimiter(stream[pos])
                {
                    pos += 1;
                }
                let raw_str = String::from_utf8_lossy(&stream[start..pos]).into_owned();
                if let Ok(num) = raw_str.parse::<f64>()
                    && num.is_finite()
                {
                    operands.push(RawOperand::Number(num, raw_str));
                } else {
                    operands.push(RawOperand::Other(raw_str));
                }
            }
            _ => {
                // Operator or keyword token.
                let start = pos;
                while pos < stream.len() && !is_pdf_whitespace(stream[pos]) && !is_pdf_delimiter(stream[pos])
                {
                    pos += 1;
                }
                if pos == start {
                    pos += 1;
                    continue;
                }
                let tok = &stream[start..pos];
                if tok == b"BT" {
                    in_text = true
                } else if tok == b"ET" {
                    in_text = false
                }

                if tok == b"BI" {
                    let (end, read) = try_skip_inline_image(stream, pos);
                    if !Extraction::add(&work.lookahead, read, work.inline_limit()) {
                        return Vec::new();
                    }
                    if let Some(after_ei) = end {
                        operands.clear();
                        pos = after_ei;
                        continue;
                    }
                }
                if tok == b"true" || tok == b"false" || tok == b"null" {
                    operands.push(RawOperand::Other(String::from_utf8_lossy(tok).into_owned()));
                    continue;
                }

                let op = String::from_utf8_lossy(tok).into_owned();
                let (kind, content) = format_command_summary(&op, &operands);
                commands.push(ContentCommand {
                    kind,
                    operator: op,
                    content,
                    operands: std::mem::take(&mut operands),
                });
            }
        }
    }

    Extraction::add(&work.tokens, pending, work.limit());
    commands
}
fn is_path_segment(data: &[u8], n: usize) -> bool {
    let end = if data.starts_with(b"re") { 2 } else { 1 };
    if data
        .get(end)
        .is_some_and(|&b| !is_pdf_whitespace(b) && !is_pdf_delimiter(b))
    {
        return false;
    }
    match &data[..end] {
        b"m" | b"l" => n == 2,
        b"v" | b"y" | b"re" => n == 4,
        b"c" => n == 6,
        _ => false,
    }
}

/// Filters content-stream commands to text blocks (`BT ... ET`) plus text-relevant graphics,
/// font, marked-content, and Form XObject operators outside `BT ... ET` (SPEC §3.6.2).
///
/// PHP equivalent: `Page::getDataCommands()`.
#[must_use]
pub fn filter_text_commands(raw: &[ContentCommand]) -> Vec<ContentCommand> {
    let mut out = Vec::with_capacity(raw.len());
    let mut in_text = false;
    let mut q_depth = 0usize;

    for cmd in raw {
        match cmd.operator.as_str() {
            "BT" => {
                in_text = true;
                out.push(cmd.clone());
            }
            "ET" => {
                in_text = false;
                out.push(cmd.clone());
            }
            "q" => {
                q_depth += 1;
                out.push(cmd.clone());
            }
            "Q" => {
                if q_depth > 0 {
                    q_depth -= 1;
                    out.push(cmd.clone());
                }
            }
            "cm" | "Tf" | "Do" | "BMC" | "BDC" | "EMC" | "MP" | "DP" => {
                out.push(cmd.clone());
            }
            _ if in_text => {
                out.push(cmd.clone());
            }
            _ => {}
        }
    }

    out
}

/// Callback context supplied by `Document`/`Page` to resolve fonts and Form XObjects during
/// content-stream text extraction.
pub(crate) trait ContentResolver {
    fn work(&self) -> &Extraction;
    fn default_font(&self) -> std::sync::Arc<Font>;
    fn font_by_name(&self, name: &str) -> Option<std::sync::Arc<Font>>;
    fn all_fonts(&self) -> Vec<std::sync::Arc<Font>>;
    fn extract_form_xobject(
        &self,
        name: &str,
        positional: bool,
        visited: &mut HashSet<ObjectId>,
    ) -> Option<String>;
}

/// Extracts text fragments from a content stream.
///
/// When `positional` is `true` (`Page::get_text`), applies coordinate-based newline/tab/space
/// insertion; when `false` (`Page::get_text_array`), returns raw decoded text fragments without
/// positional whitespace.
pub(crate) fn extract_text_fragments(
    stream: &[u8],
    config: &Config,
    resolver: &dyn ContentResolver,
    positional: bool,
    visited_xobjects: &mut HashSet<ObjectId>,
) -> Vec<String> {
    let raw = tokenize(stream, resolver.work(), false);
    let commands = filter_text_commands(&raw);
    extract_commands(&commands, config, resolver, positional, visited_xobjects, None)
}
fn extract_commands(
    commands: &[ContentCommand],
    config: &Config,
    resolver: &dyn ContentResolver,
    positional: bool,
    visited_xobjects: &mut HashSet<ObjectId>,
    mut positions: Option<&mut std::collections::HashMap<usize, String>>,
) -> Vec<String> {
    let all_fonts = resolver.all_fonts();

    let mut cm = [1.0f64, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut cm_stack = Vec::new();
    let mut tm = [1.0f64, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut td_x = 0.0f64;
    let mut td_y = 0.0f64;
    let mut tl = 0.0f64;

    let mut current_font = resolver.default_font();
    let mut current_font_size = 1.0f64;
    let mut prev_pos: Option<(f64, f64)> = None;

    enum McFrame {
        Other,
        ActualText {
            text: String,
            first_pos: Option<(f64, f64)>,
            factor_x: f64,
            factor_y: f64,
        },
        ReversedChars,
    }

    let mut actual = Vec::<usize>::new();
    let mut reversed = 0usize;
    let mut reverse_from = 0;
    let mut mc_stack: Vec<McFrame> = Vec::new();
    let mut output: Vec<String> = Vec::new();

    for (ci, cmd) in commands.iter().enumerate() {
        if matches!(cmd.operator.as_str(), "T*" | "'" | "\"") {
            td_x = 0.0;
            if let Some((x, _)) = &mut prev_pos {
                *x = 0.0;
            }
        }
        match cmd.operator.as_str() {
            "q" => cm_stack.push((cm, current_font.clone(), current_font_size)),
            "Q" => {
                if let Some(prev_cm) = cm_stack.pop() {
                    (cm, current_font, current_font_size) = prev_cm;
                }
            }
            "cm" => {
                if let Some(m) = extract_matrix_operands(&cmd.operands) {
                    cm = m;
                }
            }
            "BT" => {
                tm = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
                td_x = 0.0;
                td_y = 0.0;
                tl = 0.0;
            }
            "ET" => {}
            "Tm" => {
                if let Some(m) = extract_matrix_operands(&cmd.operands) {
                    // PHP keeps the accumulated Td offset until the next BT.
                    tm = m;
                }
            }
            "Td" => {
                if let Some((tx, ty)) = extract_pair_operands(&cmd.operands) {
                    td_x += tx * (tm[0] + tm[2]);
                    td_y += ty * (tm[1] + tm[3]);
                }
            }
            "TD" => {
                if let Some((tx, ty)) = extract_pair_operands(&cmd.operands) {
                    td_x += tx * (tm[0] + tm[2]);
                    td_y += ty * (tm[1] + tm[3]);
                    tl = -ty * (tm[1] + tm[3]);
                }
            }
            "TL" => {
                if let Some(leading) = extract_single_number(&cmd.operands) {
                    tl = leading * (tm[1] + tm[3]);
                }
            }
            "T*" => {
                td_y -= tl;
            }
            "Tf" => {
                if let Some((font_name, font_size)) = extract_tf_operands(&cmd.operands)
                    && let Some(resolved) = resolver.font_by_name(&font_name)
                {
                    current_font = resolved;
                    current_font_size = font_size;
                }
            }
            "BDC" => {
                if let Some(actual_raw) = extract_actual_text_from_bdc(&cmd.operands) {
                    let decoded = decode_actual_text(&actual_raw, &current_font, resolver.work());
                    if !decoded.is_empty() {
                        actual.push(mc_stack.len());
                        mc_stack.push(McFrame::ActualText {
                            text: decoded,
                            first_pos: None,
                            factor_x: -current_font_size * (tm[0] + tm[2]),
                            factor_y: current_font_size * (tm[1] + tm[3]),
                        });
                    } else {
                        mc_stack.push(McFrame::Other);
                    }
                } else {
                    mc_stack.push(McFrame::Other);
                }
            }
            "BMC" => {
                let is_reversed = cmd.operands.first().and_then(|o| match o {
                    RawOperand::Name(n) => Some(n.as_str()),
                    _ => None,
                }) == Some("ReversedChars");
                if is_reversed {
                    if reversed == 0 {
                        reverse_from = output.len();
                    }
                    reversed += 1;
                    mc_stack.push(McFrame::ReversedChars);
                } else {
                    mc_stack.push(McFrame::Other);
                }
            }
            "EMC" => {
                if let Some(frame) = mc_stack.pop() {
                    match frame {
                        McFrame::Other => {}
                        McFrame::ActualText {
                            text,
                            first_pos,
                            factor_x,
                            factor_y,
                        } => {
                            actual.pop();
                            let (cx, cy) = first_pos.unwrap_or((cm[4] + tm[4] + td_x, cm[5] + tm[5] + td_y));
                            let in_rev = reversed > 0;
                            emit_fragment(
                                &mut output,
                                &text,
                                cx,
                                cy,
                                factor_x,
                                factor_y,
                                &mut prev_pos,
                                positional,
                                in_rev,
                            );
                        }
                        McFrame::ReversedChars => {
                            reversed -= 1;
                            reverse_fragments(&mut output, reverse_from);
                            reverse_from = output.len();
                        }
                    }
                }
            }
            "Do" => {
                if let Some(RawOperand::Name(xobj_name)) = cmd.operands.first()
                    && let Some(mut form_text) =
                        resolver.extract_form_xobject(xobj_name, positional, visited_xobjects)
                    && !form_text.is_empty()
                {
                    if positional {
                        form_text.push(' ');
                    }
                    output.push(form_text);
                }
            }
            "Tj" | "TJ" | "'" | "\"" => {
                if cmd.operator == "'" || cmd.operator == "\"" {
                    td_y -= tl;
                }
                let current_x = cm[4] + tm[4] + td_x;
                let current_y = cm[5] + tm[5] + td_y;
                let factor_x = -current_font_size * (tm[0] + tm[2]);
                let factor_y = current_font_size * (tm[1] + tm[3]);

                // If inside an active ActualText marked-content block, suppress emitting
                // underlying text and record first position.
                if let Some(McFrame::ActualText {
                    first_pos,
                    factor_x: fx,
                    factor_y: fy,
                    text,
                }) = actual.last().and_then(|i| mc_stack.get_mut(*i))
                {
                    if first_pos.is_none() {
                        if let Some(ref mut map) = positions {
                            map.insert(ci, text.clone());
                        }
                        *first_pos = Some((current_x, current_y));
                        *fx = factor_x;
                        *fy = factor_y;
                    }
                    continue;
                }

                let text_ops = extract_text_operands(&cmd.operator, &cmd.operands);
                let mut decoded = current_font.decode_counted(
                    &text_ops,
                    factor_x,
                    config.font_space_limit(),
                    resolver.work(),
                );

                // Alternate-font retry on NUL / ASCII control chars (SPEC §3.7).
                if contains_disallowed_control_chars(&decoded) {
                    for alt_font in all_fonts.iter().take(16) {
                        if std::sync::Arc::ptr_eq(alt_font, &current_font) {
                            continue;
                        }
                        let work = resolver.work();
                        if !Extraction::add(&work.tokens, 1, work.limit()) {
                            return Vec::new();
                        }
                        let candidate = alt_font.decode_counted(
                            &text_ops,
                            factor_x,
                            config.font_space_limit(),
                            resolver.work(),
                        );
                        if !contains_disallowed_control_chars(&candidate) {
                            decoded = candidate;
                            break;
                        }
                    }
                }

                // Strip embedded CR/LF from decoded fragment (SPEC §3.6.4).
                let cleaned = decoded.replace(['\r', '\n'], "");
                if let Some(ref mut map) = positions {
                    map.insert(ci, cleaned.clone());
                }
                let in_rev = reversed > 0;

                emit_fragment(
                    &mut output,
                    &cleaned,
                    current_x,
                    current_y,
                    factor_x,
                    factor_y,
                    &mut prev_pos,
                    positional,
                    in_rev,
                );
            }
            _ => {}
        }
    }

    if reversed > 0 {
        reverse_fragments(&mut output, reverse_from)
    }
    output
}
fn reverse_fragments(output: &mut [String], reverse_from: usize) {
    for frag in output.iter_mut().skip(reverse_from) {
        // Preserve leading positional whitespace, reverse the text body.
        let trimmed_start = frag.trim_start_matches(['\n', '\t', ' ']);
        let prefix_len = frag.len() - trimmed_start.len();
        let prefix = &frag[..prefix_len];
        let body_rev: String = trimmed_start.chars().rev().collect();
        *frag = format!("{prefix}{body_rev}");
    }
}

/// Extracts positioned text matrix entries (`getDataTm`).
///
/// PHP equivalent: `Page::getDataTm(?array $dataCommands = null)`.
pub(crate) fn extract_data_tm(
    stream: &[u8],
    config: &Config,
    resolver: &dyn ContentResolver,
) -> Vec<TextMatrixEntry> {
    let raw = tokenize(stream, resolver.work(), false);
    let commands = filter_text_commands(&raw);
    let mut visited = HashSet::new();
    let mut positions = std::collections::HashMap::new();
    extract_commands(
        &commands,
        config,
        resolver,
        false,
        &mut visited,
        Some(&mut positions),
    );

    let mut concat_tm = [1.0f64, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut cm_stack: Vec<[f64; 6]> = Vec::new();
    let mut tm = [1.0f64, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut tl = 0.0f64;
    let mut font_id = "-1".to_owned();
    let mut font_size = 1.0f64;

    let mut entries = Vec::new();

    for (ci, cmd) in commands.iter().enumerate() {
        match cmd.operator.as_str() {
            "q" => cm_stack.push(concat_tm),
            "Q" => {
                if let Some(prev) = cm_stack.pop() {
                    concat_tm = prev;
                }
            }
            "cm" => {
                if let Some(m) = extract_matrix_operands(&cmd.operands) {
                    concat_tm = multiply_matrix(m, concat_tm);
                }
            }
            "BT" => {
                tm = concat_tm;
                tl = 0.0;
            }
            "Tm" => {
                if let Some(m) = extract_matrix_operands(&cmd.operands) {
                    tm = multiply_matrix(m, concat_tm);
                }
            }
            "TL" => {
                if let Some(leading) = extract_single_number(&cmd.operands) {
                    tl = leading * tm[3];
                }
            }
            "Td" => {
                if let Some((tx, ty)) = extract_pair_operands(&cmd.operands) {
                    tm[4] += tx * tm[0];
                    tm[5] += ty * tm[3];
                }
            }
            "TD" => {
                if let Some((tx, ty)) = extract_pair_operands(&cmd.operands) {
                    tm[4] += tx * tm[0];
                    tm[5] += ty * tm[3];
                    tl = -(ty * tm[3]);
                }
            }
            "T*" => {
                tm[5] -= tl;
            }
            "Tf" => {
                if let Some((name, size)) = extract_tf_operands(&cmd.operands) {
                    font_id = name;
                    font_size = size;
                }
            }
            "Tj" | "TJ" => {
                let text = positions.remove(&ci).unwrap_or_default();
                let (fi, fs) = if config.data_tm_font_info() {
                    (Some(font_id.clone()), Some(font_size))
                } else {
                    (None, None)
                };
                entries.push(TextMatrixEntry {
                    matrix: tm,
                    text,
                    font_id: fi,
                    font_size: fs,
                });
            }
            "'" | "\"" => {
                tm[5] -= tl;
                let text = positions.remove(&ci).unwrap_or_default();
                entries.push(TextMatrixEntry {
                    matrix: tm,
                    text,
                    font_id: None,
                    font_size: None,
                });
            }
            _ => {}
        }
    }

    entries
}

#[allow(clippy::too_many_arguments)]
fn emit_fragment(
    output: &mut Vec<String>,
    text: &str,
    current_x: f64,
    current_y: f64,
    factor_x: f64,
    factor_y: f64,
    prev_pos: &mut Option<(f64, f64)>,
    positional: bool,
    in_reversed: bool,
) {
    if !positional {
        output.push(text.to_owned());
        return;
    }

    let mut sep = "";
    if let Some((prev_x, prev_y)) = *prev_pos {
        let dy = (current_y - prev_y).abs();
        let y_threshold = factor_y.abs() / 4.0;
        if (y_threshold > 0.0 && dy >= y_threshold) || (y_threshold == 0.0 && dy > 0.0) {
            sep = "\n";
        } else {
            let dx = if in_reversed {
                prev_x - current_x
            } else {
                current_x - prev_x
            };
            if dx >= (factor_x * 7.0).abs() {
                sep = "\t";
            } else if dx >= (factor_x * 2.0).abs() {
                sep = " ";
            }
        }
    }

    let mut combined = if in_reversed {
        if sep == "\n" {
            format!("{sep}{text}")
        } else {
            format!("{text}{sep}")
        }
    } else {
        if sep == " "
            && let Some(last) = output.last_mut()
            && last.ends_with(' ')
        {
            last.pop();
        }
        format!("{sep}{text}")
    };

    // Collapse leading double spaces/tabs per SPEC §3.6.4.
    if combined.starts_with("  ")
        || combined.starts_with("\t ")
        || combined.starts_with(" \t")
        || combined.starts_with("\t\t")
    {
        combined = format!(" {}", &combined[2..]);
    }

    output.push(combined);

    let char_len = text.chars().count() as f64;
    let next_x = current_x - char_len * (factor_x / 2.0);
    *prev_pos = Some((next_x, current_y));
}

fn contains_disallowed_control_chars(s: &str) -> bool {
    s.bytes().any(|b| matches!(b, 0x00..=0x08 | 0x0E..=0x1F | 0x7F))
}

fn multiply_matrix(m1: [f64; 6], m2: [f64; 6]) -> [f64; 6] {
    [
        m1[0] * m2[0] + m1[1] * m2[2],
        m1[0] * m2[1] + m1[1] * m2[3],
        m1[2] * m2[0] + m1[3] * m2[2],
        m1[2] * m2[1] + m1[3] * m2[3],
        m1[4] * m2[0] + m1[5] * m2[2] + m2[4],
        m1[4] * m2[1] + m1[5] * m2[3] + m2[5],
    ]
}

fn extract_matrix_operands(operands: &[RawOperand]) -> Option<[f64; 6]> {
    if operands.len() < 6 {
        return None;
    }
    let slice = &operands[operands.len() - 6..];
    let mut m = [0.0f64; 6];
    for (dst, op) in m.iter_mut().zip(slice.iter()) {
        if let RawOperand::Number(n, _) = op {
            *dst = *n;
        } else {
            return None;
        }
    }
    Some(m)
}

fn extract_pair_operands(operands: &[RawOperand]) -> Option<(f64, f64)> {
    if operands.len() < 2 {
        return None;
    }
    let a = match &operands[operands.len() - 2] {
        RawOperand::Number(n, _) => *n,
        _ => return None,
    };
    let b = match &operands[operands.len() - 1] {
        RawOperand::Number(n, _) => *n,
        _ => return None,
    };
    Some((a, b))
}

fn extract_single_number(operands: &[RawOperand]) -> Option<f64> {
    match operands.last()? {
        RawOperand::Number(n, _) => Some(*n),
        _ => None,
    }
}

fn extract_tf_operands(operands: &[RawOperand]) -> Option<(String, f64)> {
    if operands.len() < 2 {
        return None;
    }
    let name = match &operands[operands.len() - 2] {
        RawOperand::Name(n) => n.clone(),
        _ => return None,
    };
    let size = match &operands[operands.len() - 1] {
        RawOperand::Number(n, _) => *n,
        _ => return None,
    };
    Some((name, size))
}

fn extract_text_operands(operator: &str, operands: &[RawOperand]) -> Vec<TextOperand> {
    let mut out = Vec::new();
    match operator {
        "TJ" => {
            if let Some(RawOperand::Array(items)) = operands.last() {
                for item in items {
                    match item {
                        RawOperand::LiteralString(raw) => {
                            out.push(TextOperand::LiteralString(raw.clone()));
                        }
                        RawOperand::HexString(raw) => {
                            out.push(TextOperand::HexString(raw.clone()));
                        }
                        RawOperand::Number(n, _) => {
                            out.push(TextOperand::Spacing(*n));
                        }
                        _ => {}
                    }
                }
            }
        }
        _ => {
            if let Some(last) = operands.last() {
                match last {
                    RawOperand::LiteralString(raw) => {
                        out.push(TextOperand::LiteralString(raw.clone()));
                    }
                    RawOperand::HexString(raw) => {
                        out.push(TextOperand::HexString(raw.clone()));
                    }
                    _ => {}
                }
            }
        }
    }
    out
}

fn extract_actual_text_from_bdc(operands: &[RawOperand]) -> Option<Vec<TextOperand>> {
    for op in operands {
        if let RawOperand::Dict(dict_bytes) = op {
            // Find `/ActualText` inside the property dictionary bytes.
            if let Some(rel) = find_subslice(dict_bytes, b"/ActualText") {
                let mut pos = rel + b"/ActualText".len();
                skip_content_ws_and_comments(dict_bytes, &mut pos);
                match dict_bytes.get(pos) {
                    Some(&b'(') => {
                        let (inner, _) = scan_literal_string(dict_bytes, pos)?;
                        return Some(vec![TextOperand::LiteralString(inner.to_vec())]);
                    }
                    Some(&b'<') if dict_bytes.get(pos + 1) != Some(&b'<') => {
                        let (inner, _) = scan_hex_string(dict_bytes, pos)?;
                        return Some(vec![TextOperand::HexString(inner.to_vec())]);
                    }
                    Some(&b'[') => {
                        let (items, _) = scan_content_array(dict_bytes, pos);
                        let ops = items
                            .into_iter()
                            .filter_map(|item| match item {
                                RawOperand::LiteralString(s) => Some(TextOperand::LiteralString(s)),
                                RawOperand::HexString(s) => Some(TextOperand::HexString(s)),
                                _ => None,
                            })
                            .collect();
                        return Some(ops);
                    }
                    _ => {}
                }
            }
        }
    }
    None
}

fn decode_actual_text(ops: &[TextOperand], font: &Font, work: &Extraction) -> String {
    let mut out = String::new();
    for op in ops {
        match op {
            TextOperand::LiteralString(raw) => {
                let unescaped = unescape_literal_string(raw);
                let bytes = decode_utf16be_if_bom(&unescaped);
                if let Ok(s) = std::str::from_utf8(&bytes) {
                    if !work.decode(bytes.len() * 2) {
                        return String::new();
                    }
                    out.push_str(s);
                } else {
                    out.push_str(&font.content_counted(&bytes, work));
                }
            }
            TextOperand::HexString(raw) => {
                let decoded = crate::font::decode_raw_hex_bytes(raw);
                let bytes = decode_utf16be_if_bom(&decoded);
                if let Ok(s) = std::str::from_utf8(&bytes) {
                    if !work.decode(bytes.len() * 2) {
                        return String::new();
                    }
                    out.push_str(s);
                } else {
                    out.push_str(&font.content_counted(&bytes, work));
                }
            }
            TextOperand::Spacing(_) => {}
        }
    }
    out
}

fn format_command_summary(operator: &str, operands: &[RawOperand]) -> (String, String) {
    if operands.is_empty() {
        return (String::new(), String::new());
    }
    let kind = match operands.first() {
        Some(RawOperand::Name(_)) => "/".to_owned(),
        Some(RawOperand::LiteralString(_)) => "(".to_owned(),
        Some(RawOperand::HexString(_)) => "<".to_owned(),
        Some(RawOperand::Array(_)) => "[".to_owned(),
        Some(RawOperand::Dict(_)) => "<<".to_owned(),
        _ => String::new(),
    };
    let content = if operands.len() == 1 {
        match &operands[0] {
            RawOperand::LiteralString(raw) => String::from_utf8_lossy(raw).into_owned(),
            RawOperand::HexString(raw) => String::from_utf8_lossy(raw).into_owned(),
            RawOperand::Name(n) => n.clone(),
            RawOperand::Number(_, raw) => raw.clone(),
            RawOperand::Array(items) => format_array_operand(items),
            RawOperand::Dict(raw) => String::from_utf8_lossy(raw).into_owned(),
            RawOperand::Other(s) => s.clone(),
        }
    } else if operator == "Tf" && operands.len() == 2 {
        format!(
            "{} {}",
            format_single_operand(&operands[0]),
            format_single_operand(&operands[1])
        )
    } else {
        operands
            .iter()
            .map(format_single_operand)
            .collect::<Vec<_>>()
            .join(" ")
    };
    (kind, content)
}

fn format_single_operand(op: &RawOperand) -> String {
    match op {
        RawOperand::LiteralString(raw) => format!("({})", String::from_utf8_lossy(raw)),
        RawOperand::HexString(raw) => format!("<{}>", String::from_utf8_lossy(raw)),
        RawOperand::Name(n) => n.clone(),
        RawOperand::Number(_, raw) => raw.clone(),
        RawOperand::Array(items) => format!("[{}]", format_array_operand(items)),
        RawOperand::Dict(raw) => String::from_utf8_lossy(raw).into_owned(),
        RawOperand::Other(s) => s.clone(),
    }
}

fn format_array_operand(items: &[RawOperand]) -> String {
    items
        .iter()
        .map(format_single_operand)
        .collect::<Vec<_>>()
        .join(" ")
}

fn scan_content_array(stream: &[u8], start: usize) -> (Vec<RawOperand>, usize) {
    array_counted(stream, start, &Extraction::default())
}
fn array_counted(stream: &[u8], start: usize, work: &Extraction) -> (Vec<RawOperand>, usize) {
    let mut pos = start + 1;
    let mut items = Vec::new();
    let mut depth = 1usize;

    while pos < stream.len() && depth > 0 {
        if !Extraction::add(&work.tokens, 1, work.limit()) {
            return (vec![], stream.len());
        }
        skip_content_ws_and_comments(stream, &mut pos);
        if pos >= stream.len() {
            break;
        }
        match stream[pos] {
            b']' => {
                depth -= 1;
                pos += 1;
            }
            b'[' => {
                depth += 1;
                pos += 1;
            }
            b'(' => {
                if let Some((inner, next_pos)) = scan_literal_string(stream, pos) {
                    items.push(RawOperand::LiteralString(inner.to_vec()));
                    pos = next_pos;
                } else {
                    break;
                }
            }
            b'<' if stream.get(pos + 1) == Some(&b'<') => {
                let end = skip_dict_literal(stream, pos);
                items.push(RawOperand::Dict(stream[pos..end].to_vec()));
                pos = end;
            }
            b'<' => {
                if let Some((inner, next_pos)) = scan_hex_string(stream, pos) {
                    items.push(RawOperand::HexString(inner.to_vec()));
                    pos = next_pos;
                } else {
                    break;
                }
            }
            b'/' => {
                let s = pos + 1;
                pos = s;
                while pos < stream.len() && !is_pdf_whitespace(stream[pos]) && !is_pdf_delimiter(stream[pos])
                {
                    pos += 1;
                }
                items.push(RawOperand::Name(decode_name_entities(&stream[s..pos])));
            }
            _ => {
                let s = pos;
                while pos < stream.len() && !is_pdf_whitespace(stream[pos]) && !is_pdf_delimiter(stream[pos])
                {
                    pos += 1;
                }
                if pos == s {
                    pos += 1;
                    continue;
                }
                let raw_str = String::from_utf8_lossy(&stream[s..pos]).into_owned();
                if let Ok(num) = raw_str.parse::<f64>()
                    && num.is_finite()
                {
                    items.push(RawOperand::Number(num, raw_str));
                } else {
                    items.push(RawOperand::Other(raw_str));
                }
            }
        }
    }

    (items, pos)
}

fn skip_dict_literal(stream: &[u8], start: usize) -> usize {
    let mut pos = start;
    let mut depth = 0usize;
    while pos < stream.len() {
        if stream[pos] == b'(' {
            if let Some((_, next)) = scan_literal_string(stream, pos) {
                pos = next;
                continue;
            }
            return stream.len();
        }
        if stream.get(pos..pos + 2) == Some(b"<<") {
            depth += 1;
            pos += 2;
            continue;
        }
        if stream.get(pos..pos + 2) == Some(b">>") {
            depth = depth.saturating_sub(1);
            pos += 2;
            if depth == 0 {
                return pos;
            }
            continue;
        }
        pos += 1;
    }
    pos
}

/// Attempts to skip an inline image `BI <image dict> ID <binary data> EI` starting right after
/// `BI`. Returns `Some(pos_after_ei)` if a valid inline image with width & height keys is found.
fn try_skip_inline_image(stream: &[u8], after_bi: usize) -> (Option<usize>, usize) {
    let mut pos = after_bi;
    let header_end = stream.len().min(after_bi.saturating_add(4096));
    let full = stream;
    let stream = &full[..header_end];
    let mut has_width = false;
    let mut has_height = false;
    let mut id_end = None;

    while pos < header_end {
        skip_content_ws_and_comments(&stream[..header_end], &mut pos);
        if pos >= header_end {
            return (None, pos - after_bi);
        }
        if stream[pos] == b'/' {
            let s = pos + 1;
            pos = s;
            while pos < stream.len() && !is_pdf_whitespace(stream[pos]) && !is_pdf_delimiter(stream[pos]) {
                pos += 1;
            }
            let key = &stream[s..pos];
            if key == b"W" || key == b"Width" {
                has_width = true;
            } else if key == b"H" || key == b"Height" {
                has_height = true;
            }
        } else if stream[pos] == b'(' {
            let Some((_, next)) = scan_literal_string(stream, pos) else {
                return (None, header_end - after_bi);
            };
            pos = next;
        } else if stream[pos] == b'[' {
            let (_, next) = scan_content_array(stream, pos);
            pos = next;
        } else if stream.get(pos..pos + 2) == Some(b"ID")
            && stream.get(pos + 2).is_some_and(|&b| is_pdf_whitespace(b))
        {
            // Single whitespace byte follows `ID` before binary data.
            pos += 3;
            id_end = Some(pos);
            break;
        } else {
            pos += 1;
        }
    }

    if !has_width || !has_height {
        return (None, pos - after_bi);
    }

    let Some(data_start) = id_end else {
        return (None, pos - after_bi);
    };
    let stream = full;
    let mut scan = data_start;
    while scan + 1 < stream.len() {
        if stream[scan] == b'E'
            && stream[scan + 1] == b'I'
            && (scan == data_start || is_pdf_whitespace(stream[scan - 1]))
            && stream
                .get(scan + 2)
                .is_none_or(|&b| is_pdf_whitespace(b) || is_pdf_delimiter(b))
        {
            return (Some(scan + 2), data_start - after_bi);
        }
        scan += 1;
    }

    (None, stream.len() - after_bi)
}

fn skip_content_ws_and_comments(stream: &[u8], pos: &mut usize) {
    while *pos < stream.len() {
        let b = stream[*pos];
        if is_pdf_whitespace(b) {
            *pos += 1;
        } else if b == b'%' {
            *pos += 1;
            while *pos < stream.len() && stream[*pos] != b'\n' && stream[*pos] != b'\r' {
                *pos += 1;
            }
        } else {
            break;
        }
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[test]
fn segment_coordinates() {
    for all in [false, true] {
        let work = Extraction::new(&Config::new().with_max_page_tokens(2));
        tokenize(b"1 2 m 3 4 l", &work, all);
        assert_eq!(work.check().is_err(), all);
    }
}
#[test]
fn content_operands() {
    for data in [b"BT ET < BT".as_slice(), b"BT ET [< BT"] {
        let work = Extraction::default();
        assert_eq!(tokenize(data, &work, true).len(), 2);
    }
    let work = Extraction::default();
    work.scanned.set((256 << 20) - 2);
    tokenize(b"BT", &work, true);
    assert!(work.check().is_ok());
    tokenize(b"ET", &work, true);
    assert!(work.check().is_err());
}
#[test]
fn inline_image_reads() {
    let img = "BI /W 1 /H 1 ID x EI ";
    let data = img.repeat(10000) + "BT ET";
    let work = Extraction::default();
    assert_eq!(tokenize(data.as_bytes(), &work, true).len(), 2);
    assert_eq!(work.lookahead.get(), " /W 1 /H 1 ID ".len() * 10000);
    work.lookahead.set((32 << 20) - 1);
    tokenize(img.as_bytes(), &work, true);
    assert!(work.check().is_err());
}
