//! Cross-reference table, cross-reference stream, indirect object, and `/ObjStm` parser
//! per ISO 32000-1 §7.5.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::config::Config;
use crate::element::{Element, Header, ObjectId};
use crate::error::{LimitKind, PdfError};
use crate::filters::{DecodeParams, FilterHelper};
use crate::lexer::{self, is_pdf_delimiter, is_pdf_whitespace, skip_ws_and_comments};

/// Parsed indirect object before specialization into `Document` types.
#[derive(Clone, Debug)]
pub(crate) struct RawParsedObject {
    pub id: ObjectId,
    pub header: Header,
    pub content: Option<Vec<u8>>,
    pub remaining_filters: Option<(std::sync::Arc<[String]>, usize)>,
}

struct ParsedIndirect<'a> {
    id: ObjectId,
    scan_end: usize,
    header: Header,
    raw_element: Option<Element>,
    raw_stream: Option<&'a [u8]>,
}

/// Result of parsing a PDF's cross-reference structure and indirect objects.
#[derive(Clone, Debug)]
pub(crate) struct ParsedPdf {
    pub work: crate::budget::WorkBudget,
    pub trailer: Header,
    pub objects: Vec<RawParsedObject>,
}

#[derive(Clone, Copy, Debug)]
enum XrefEntry {
    Free,
    Uncompressed { offset: usize },
    Compressed { obj_stm: u32, index: usize },
}

struct CachedStream {
    bytes: Vec<u8>,
    remaining: Option<(Arc<[String]>, usize)>,
}

struct Streams {
    decoded: usize,
    input: crate::filters::InputBudget,
    xrefs: HashMap<usize, CachedStream>,
}
enum XrefSource {
    Primary(usize),
    Supplement(usize),
}

/// Parses raw PDF bytes into a trailer dictionary and ordered indirect objects.
pub(crate) fn parse_pdf(input: &[u8], config: &Config) -> Result<ParsedPdf, PdfError> {
    if input.is_empty() {
        return Err(PdfError::EmptyPdf);
    }
    if config.max_input_bytes() > 0 && input.len() > config.max_input_bytes() {
        return Err(PdfError::LimitExceeded {
            kind: LimitKind::InputBytes,
            limit: config.max_input_bytes(),
        });
    }

    let header_pos = find_subslice(input, b"%PDF-").ok_or(PdfError::MissingPdfHeader)?;
    let pdf_slice = &input[header_pos..];

    let startxref_offset = find_last_startxref(pdf_slice)?;

    // Line-ending normalization fallback (SPEC §3.1.3 & xref.line_endings).
    let data: Cow<'_, [u8]> = if is_valid_xref_location(pdf_slice, startxref_offset) {
        Cow::Borrowed(pdf_slice)
    } else if pdf_slice.windows(2).any(|w| w == b"\r\n") {
        let normalized = normalize_crlf(pdf_slice);
        if is_valid_xref_location(&normalized, startxref_offset) {
            Cow::Owned(normalized)
        } else {
            return Err(PdfError::InvalidXref(
                "Unable to find xref (PDF corrupted?)".to_owned(),
            ));
        }
    } else {
        return Err(PdfError::InvalidXref(
            "Unable to find xref (PDF corrupted?)".to_owned(),
        ));
    };

    let mut count = lexer::ValueCounter::new(config.max_values());
    let mut streams = Streams {
        decoded: 0,
        input: crate::filters::InputBudget::new(input.len()),
        xrefs: HashMap::new(),
    };
    let (trailer, xref_entries) =
        parse_xref_chain(&data, startxref_offset, config, &mut streams, &mut count)?;

    // Encryption gate (SPEC §3.1.4 & xref.encryption_detection).
    if trailer.has("Encrypt")
        && !matches!(trailer.get("Encrypt"), Element::Null)
        && !config.ignore_encryption()
    {
        return Err(PdfError::EncryptedPdf);
    }

    // Collect uncompressed object entries in deterministic offset/ID order.
    let mut uncompressed: Vec<(ObjectId, usize)> = Vec::new();
    let mut compressed_ids: HashMap<ObjectId, (u32, usize)> = HashMap::new();
    for (&id, &entry) in &xref_entries {
        match entry {
            XrefEntry::Free => {}
            XrefEntry::Uncompressed { offset } => uncompressed.push((id, offset)),
            XrefEntry::Compressed { obj_stm, index } => {
                compressed_ids.insert(id, (obj_stm, index));
            }
        }
    }
    uncompressed.sort_by_key(|(id, _)| *id);

    if uncompressed.len() > config.max_objects() {
        return Err(PdfError::LimitExceeded {
            kind: LimitKind::Objects,
            limit: config.max_objects(),
        });
    }

    // Pass 1: parse headers and locate raw stream slices for all uncompressed objects.
    struct StagedObject<'a> {
        offset: usize,
        id: ObjectId,
        header: Header,
        raw_element: Option<Element>,
        raw_stream: Option<&'a [u8]>,
    }

    let mut staged: Vec<StagedObject<'_>> = Vec::with_capacity(uncompressed.len());
    let mut staged_index: HashMap<ObjectId, usize> = HashMap::with_capacity(uncompressed.len());

    let mut offsets: Vec<_> = uncompressed.iter().map(|&(_, pos)| pos).collect();
    offsets.sort_unstable();
    offsets.dedup();
    let work = crate::budget::WorkBudget::default();

    let mut parsed_offsets = HashSet::new();
    for (id, offset) in uncompressed {
        if !parsed_offsets.insert(offset) {
            continue;
        }
        let end = offsets
            .get(offsets.partition_point(|&pos| pos <= offset))
            .copied()
            .unwrap_or(data.len())
            .min(data.len());
        if offset >= data.len() {
            continue;
        }

        // Preserve the original boundaries between neighboring object entries.
        let mut start = offset;
        skip_ws_and_comments(&data[..end], &mut start);
        if let Some(ParsedIndirect {
            id: candidate,
            header,
            raw_element,
            raw_stream,
            ..
        }) = parse_indirect_object_at(&data[..end], start, config.max_nesting_depth(), &mut count)
        {
            // Prefer the actual header when two entries share a physical offset.
            let id = if candidate != id
                && matches!(xref_entries.get(&candidate),Some(XrefEntry::Uncompressed{offset:other}) if *other==offset)
            {
                candidate
            } else {
                id
            };
            let idx = staged.len();
            staged.push(StagedObject {
                offset: start,
                id,
                header,
                raw_element,
                raw_stream,
            });
            staged_index.insert(id, idx);
        }
        count.check()?;
    }

    // Helper to resolve an indirect Element reference (e.g. /Length or /Filter) safely.
    let resolve_staged_element = |id: ObjectId| {
        let mut current = id;
        for _ in 0..config.max_indirection_depth() {
            let item = &staged[*staged_index.get(&current)?];
            match item.raw_element.as_ref() {
                Some(Element::XRef(next)) => current = *next,
                value => return Some((value, &item.header)),
            }
        }
        None
    };
    // Pass 2: decode streams and build objects.
    let mut object_map: HashMap<ObjectId, RawParsedObject> = HashMap::with_capacity(staged.len());
    let mut object_order: Vec<ObjectId> = Vec::with_capacity(staged.len());
    let mut obj_stms: Vec<(ObjectId, Header, Vec<u8>)> = Vec::new();

    let mut lengths = HashMap::new();
    let mut filter_cache = HashMap::new();
    let mut parm_cache = HashMap::new();
    let mut dicts = HashMap::new();
    for item in &staged {
        let is_image = item.header.get("Type").as_name() == Some("XObject")
            && item.header.get("Subtype").as_name() == Some("Image");

        let (content, remaining_filters) = if let Some(raw_slice) = item.raw_stream {
            if let Some(cached) = streams.xrefs.remove(&item.offset) {
                (Some(cached.bytes), cached.remaining)
            } else if is_image && !config.retain_image_content() {
                (None, None)
            } else {
                let length = item.header.get("Length");
                let length_hint = match length.as_xref() {
                    Some(id) => *lengths
                        .entry(id)
                        .or_insert_with(|| resolve_staged_element(id).and_then(|(el, _)| el?.as_usize())),
                    None => length.as_usize(),
                };
                let trimmed_slice = slice_stream_by_length(raw_slice, length_hint);
                let mut names = || {
                    extract_filter_names(
                        &item.header,
                        &resolve_staged_element,
                        config,
                        &mut streams.decoded,
                    )
                    .map(Arc::<[String]>::from)
                };
                let filters = match item.header.get("Filter").as_xref() {
                    Some(id) => match filter_cache.entry(id) {
                        std::collections::hash_map::Entry::Occupied(e) => Arc::clone(e.get()),
                        std::collections::hash_map::Entry::Vacant(e) => Arc::clone(e.insert(names()?)),
                    },
                    None => names()?,
                };
                let mut params = || extract_decode_parms(&item.header, &resolve_staged_element, &mut dicts);
                let decode_parms = match item.header.get("DecodeParms").as_xref() {
                    Some(id) => parm_cache.entry(id).or_insert_with(params).clone(),
                    None => params(),
                };

                let (decoded, remaining) = apply_filter_chain(
                    trimmed_slice,
                    if is_image && large_image(&item.header, config.decode_memory_limit()) {
                        &[]
                    } else {
                        &filters
                    },
                    &decode_parms,
                    config,
                    &mut streams,
                )?;
                (
                    Some(decoded),
                    (remaining < filters.len()).then_some((filters, remaining)),
                )
            }
        } else {
            (Some(Vec::new()), None)
        };

        if item.header.get("Type").as_name() == Some("ObjStm") {
            if let Some(bytes) = content {
                obj_stms.push((item.id, item.header.clone(), bytes));
            }
            // Discard the ObjStm container itself from the document object map (SPEC §3.1.5).
            continue;
        }

        if !object_map.contains_key(&item.id) {
            object_order.push(item.id);
        }
        object_map.insert(
            item.id,
            RawParsedObject {
                id: item.id,
                header: item.header.clone(),
                content,
                remaining_filters,
            },
        );
    }

    // Pass 3: expand `/Type /ObjStm` compressed object streams (ISO 32000-1 §7.5.7).
    for (stm_id, stm_header, stm_bytes) in obj_stms {
        expand_obj_stm(
            &mut count,
            stm_id,
            &stm_header,
            &stm_bytes,
            &compressed_ids,
            config,
            &mut object_map,
            &mut object_order,
        )?;
    }

    count.check()?;
    if object_map.is_empty() {
        return Err(PdfError::EmptyObjectList);
    }

    let mut objects = Vec::with_capacity(object_order.len());
    for id in object_order {
        if let Some(obj) = object_map.remove(&id) {
            objects.push(obj);
        }
    }

    Ok(ParsedPdf {
        work,
        trailer,
        objects,
    })
}

fn find_last_startxref(data: &[u8]) -> Result<usize, PdfError> {
    let needle = b"startxref";
    let mut search_end = data.len();

    while let Some(pos) = rfind_subslice(&data[..search_end], needle) {
        let mut idx = pos + needle.len();
        skip_ws_and_comments(&data[..search_end], &mut idx);
        let num_start = idx;
        while idx < data.len() && data[idx].is_ascii_digit() {
            idx += 1;
        }
        if idx > num_start
            && let Ok(s) = std::str::from_utf8(&data[num_start..idx])
            && let Ok(offset) = s.parse::<usize>()
        {
            return Ok(offset);
        }
        if pos == 0 {
            break;
        }
        search_end = pos;
    }

    Err(PdfError::InvalidXref("Unable to find startxref".to_owned()))
}

fn is_valid_xref_location(data: &[u8], offset: usize) -> bool {
    if offset >= data.len() {
        return false;
    }
    let mut pos = offset;
    skip_ws_and_comments(data, &mut pos);
    if data.get(pos..pos + 4) == Some(b"xref") {
        return true;
    }
    parse_obj_header_prefix(data, pos).is_some()
}

fn normalize_crlf(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        if data[i] == b'\r' && data.get(i + 1) == Some(&b'\n') {
            out.push(b'\n');
            i += 2;
        } else {
            out.push(data[i]);
            i += 1;
        }
    }
    out
}

fn parse_xref_chain(
    data: &[u8],
    initial_offset: usize,
    config: &Config,
    streams: &mut Streams,
    values: &mut lexer::ValueCounter,
) -> Result<(Header, HashMap<ObjectId, XrefEntry>), PdfError> {
    let mut entries: HashMap<ObjectId, XrefEntry> = HashMap::new();
    let mut outer_trailer: Option<Header> = None;
    let mut visited_offsets: HashSet<usize> = HashSet::new();
    let mut seen = HashSet::new();
    let mut next_offset = Some(initial_offset);
    let mut sections = 0usize;
    let mut total_entries = 0usize;

    while let Some(offset) = next_offset {
        if offset >= data.len() {
            return Err(PdfError::InvalidXref(
                "Unable to find xref (PDF corrupted?)".to_owned(),
            ));
        }
        let mut pos = offset;
        skip_ws_and_comments(data, &mut pos);
        values.scan(pos - offset)?;
        if !visited_offsets.insert(pos) {
            break;
        }
        sections += 1;
        if sections > config.max_xref_sections() {
            return Err(PdfError::LimitExceeded {
                kind: LimitKind::XrefSections,
                limit: config.max_xref_sections(),
            });
        }
        let mut section = HashMap::new();
        let section_trailer = if data.get(pos..pos + 4) == Some(b"xref") {
            pos += 4;
            parse_classic_xref_section(data, pos, config, &mut total_entries, &mut section, values)?
        } else if parse_obj_header_prefix(data, pos).is_some() {
            parse_xref_stream_section(
                data,
                XrefSource::Primary(pos),
                config,
                &mut total_entries,
                &mut section,
                streams,
                values,
            )?
        } else {
            return Err(PdfError::InvalidXref(
                "Unable to find xref (PDF corrupted?)".to_owned(),
            ));
        };

        let prev = section_trailer.get("Prev").as_usize();
        // Hybrid-reference PDFs may also carry /XRefStm in a classic trailer.
        if let Some(xref_stm_off) = section_trailer.get("XRefStm").as_usize()
            && xref_stm_off < data.len()
        {
            let mut stm_pos = xref_stm_off;
            skip_ws_and_comments(data, &mut stm_pos);
            values.scan(stm_pos - xref_stm_off)?;
            if visited_offsets.insert(stm_pos) && parse_obj_header_prefix(data, stm_pos).is_some() {
                let mut supplement = HashMap::new();
                let _ = parse_xref_stream_section(
                    data,
                    XrefSource::Supplement(stm_pos),
                    config,
                    &mut total_entries,
                    &mut supplement,
                    streams,
                    values,
                )?;
                let active: HashSet<_> = section
                    .iter()
                    .filter(|(_, e)| !matches!(e, XrefEntry::Free))
                    .map(|(id, _)| id.num)
                    .collect();
                for (id, e) in supplement {
                    if !active.contains(&id.num) {
                        section.remove(&ObjectId::new(id.num, 0));
                        section.insert(id, e);
                    }
                }
            }
        }

        let mut ordered: Vec<_> = section.into_iter().collect();
        ordered.sort_unstable_by_key(|(id, _)| std::cmp::Reverse(id.generation));
        for (id, entry) in ordered {
            if seen.insert(id.num) {
                entries.insert(id, entry);
            }
        }
        if outer_trailer.is_none() {
            outer_trailer = Some(extract_trailer_fields(&section_trailer));
        }

        next_offset = prev.filter(|&o| o != 0);
    }

    let trailer = outer_trailer.ok_or(PdfError::MissingTrailer)?;
    Ok((trailer, entries))
}

fn extract_trailer_fields(dict: &Header) -> Header {
    let mut out = Header::new();
    for key in ["Size", "Root", "Encrypt", "Info", "ID"] {
        let el = dict.get(key);
        if !el.is_missing() {
            out.set(key, el.clone());
        }
    }
    out
}

fn parse_classic_xref_section(
    data: &[u8],
    mut pos: usize,
    config: &Config,
    total_entries: &mut usize,
    entries: &mut HashMap<ObjectId, XrefEntry>,
    values: &mut lexer::ValueCounter,
) -> Result<Header, PdfError> {
    let section_start = pos;
    loop {
        skip_ws_and_comments(data, &mut pos);
        if pos >= data.len() {
            return Err(PdfError::MissingTrailer);
        }
        if data.get(pos..pos + 7) == Some(b"trailer") {
            pos += 7;
            break;
        }

        // Subsection header: <first_obj> <count>
        let (first_obj, p1) = scan_usize_token(data, pos)
            .ok_or_else(|| PdfError::InvalidXref("Invalid xref subsection header".to_owned()))?;
        let mut p2 = p1;
        skip_ws_and_comments(data, &mut p2);
        let (count, p3) = scan_usize_token(data, p2)
            .ok_or_else(|| PdfError::InvalidXref("Invalid xref subsection count".to_owned()))?;
        pos = p3;

        *total_entries = total_entries.saturating_add(count);
        if *total_entries > config.max_xref_entries() {
            return Err(PdfError::LimitExceeded {
                kind: LimitKind::XrefEntries,
                limit: config.max_xref_entries(),
            });
        }

        for i in 0..count {
            skip_ws_and_comments(data, &mut pos);
            if data[pos..].starts_with(b"trailer") {
                break;
            }
            if let Some(row) = data.get(pos..pos + 18)
                && row[10] == b' '
                && row[16] == b' '
                && matches!(row[17], b'n' | b'f')
                && !row[..10].iter().all(u8::is_ascii_digit)
            {
                pos += 18;
                continue;
            }
            let (entry_offset, p_off) = scan_usize_token(data, pos)
                .ok_or_else(|| PdfError::InvalidXref("Invalid xref entry offset".to_owned()))?;
            let mut p_gen_start = p_off;
            skip_ws_and_comments(data, &mut p_gen_start);
            let (entry_gen, p_gen) = scan_usize_token(data, p_gen_start)
                .ok_or_else(|| PdfError::InvalidXref("Invalid xref entry generation".to_owned()))?;
            let mut p_flag = p_gen;
            skip_ws_and_comments(data, &mut p_flag);
            if data[p_gen..p_flag].iter().any(|b| matches!(b, b'\r' | b'\n'))
                && data.get(p_flag).is_some_and(u8::is_ascii_digit)
            {
                break;
            }
            let &flag = data
                .get(p_flag)
                .ok_or_else(|| PdfError::InvalidXref("Truncated xref entry".to_owned()))?;
            pos = p_flag + 1;

            if flag == b'f'
                && let Ok(num) = u32::try_from(first_obj.saturating_add(i))
            {
                entries.insert(ObjectId::new(num, 0), XrefEntry::Free);
            }
            if flag == b'n' && entry_offset > 0 {
                let obj_num = u32::try_from(first_obj.saturating_add(i)).unwrap_or(u32::MAX);
                let gen_num = u16::try_from(entry_gen).unwrap_or(0);
                let id = ObjectId::new(obj_num, gen_num);
                entries
                    .entry(id)
                    .or_insert(XrefEntry::Uncompressed { offset: entry_offset });
            } else if flag != b'f' && flag != b'n' {
                return Err(PdfError::InvalidXref(format!(
                    "Invalid xref entry flag byte: 0x{flag:02X}"
                )));
            }
        }
    }

    skip_ws_and_comments(data, &mut pos);
    let parsed = lexer::header_counted(&data[pos..], config.max_nesting_depth(), values);
    values.check()?;
    let (trailer, consumed) = parsed.map_err(|_| PdfError::MissingTrailer)?;
    values.scan(pos - section_start + consumed)?;
    Ok(trailer)
}

fn parse_xref_stream_section(
    data: &[u8],
    source: XrefSource,
    config: &Config,
    total_entries: &mut usize,
    entries: &mut HashMap<ObjectId, XrefEntry>,
    streams: &mut Streams,
    values: &mut lexer::ValueCounter,
) -> Result<Header, PdfError> {
    let offset = match source {
        XrefSource::Primary(n) | XrefSource::Supplement(n) => n,
    };
    let parsed = parse_indirect_object_at(data, offset, config.max_nesting_depth(), values);
    values.check()?;
    let ParsedIndirect {
        header,
        raw_stream,
        scan_end,
        ..
    } = parsed.ok_or_else(|| PdfError::InvalidXref("Malformed cross-reference stream object".to_owned()))?;

    if header.get("Type").as_name() != Some("XRef") {
        return Err(PdfError::InvalidXref(
            "Cross-reference object missing /Type /XRef".to_owned(),
        ));
    }

    let raw_slice =
        raw_stream.ok_or_else(|| PdfError::InvalidXref("Cross-reference stream missing body".to_owned()))?;
    let length_hint = header.get("Length").as_usize();
    values.scan(scan_end - offset)?;
    let trimmed = slice_stream_by_length(raw_slice, length_hint);

    let no_resolve = |_: ObjectId| None;
    let filters = extract_filter_names(&header, &no_resolve, config, &mut streams.decoded)?;
    let parms = extract_decode_parms(&header, &no_resolve, &mut HashMap::new());

    // XRef streams must decode strictly (corrupt predictor or stream is an XRef error).
    let mut strict_cfg = config.clone();
    strict_cfg = strict_cfg
        .with_ignore_filter_decoding_errors(false)
        .with_ignore_missing_filter_decoders(false);
    let decoded = match apply_filter_chain(trimmed, &filters, &parms, &strict_cfg, streams) {
        Ok((bytes, _)) => bytes,
        Err(PdfError::FilterDecode { filter, .. })
            if matches!(source, XrefSource::Supplement(_))
                && config.ignore_filter_decoding_errors()
                && filter == "FlateDecode" =>
        {
            // The classic table remains authoritative if the supplemental data cannot be inflated.
            streams.xrefs.insert(
                offset,
                CachedStream {
                    bytes: trimmed.to_vec(),
                    remaining: Some((filters.into(), 0)),
                },
            );
            return Ok(header);
        }
        Err(e) => return Err(e),
    };

    // Parse `/W [w0 w1 w2]`.
    let w_arr = header
        .get("W")
        .as_array()
        .ok_or_else(|| PdfError::InvalidXref("XRef stream missing /W array".to_owned()))?;
    if w_arr.len() != 3 {
        return Err(PdfError::InvalidXref(
            "XRef stream /W must have 3 entries".to_owned(),
        ));
    }
    let w0 = w_arr[0].as_usize().unwrap_or(0);
    let w1 = w_arr[1].as_usize().unwrap_or(0);
    let w2 = w_arr[2].as_usize().unwrap_or(0);
    if w0 > 8 || w1 > 8 || w2 > 8 {
        return Err(PdfError::InvalidXref(
            "XRef stream /W field width exceeds 8 bytes".to_owned(),
        ));
    }
    let row_size = w0 + w1 + w2;
    if row_size == 0 {
        return Err(PdfError::InvalidXref("XRef stream /W row size is 0".to_owned()));
    }

    // Parse `/Index [first count ...]` or default `[0 Size]`.
    let size = header.get("Size").as_usize().unwrap_or(0);
    let index_pairs: Vec<(usize, usize)> = if let Some(arr) = header.get("Index").as_array() {
        if !arr.len().is_multiple_of(2) {
            return Err(PdfError::InvalidXref(
                "XRef stream /Index must have an even number of entries".to_owned(),
            ));
        }
        let mut pairs = Vec::with_capacity(arr.len() / 2);
        let mut i = 0;
        while i + 1 < arr.len() {
            let first = arr[i].as_usize().unwrap_or(0);
            let count = arr[i + 1].as_usize().unwrap_or(0);
            pairs.push((first, count));
            i += 2;
        }
        pairs
    } else {
        vec![(0, size)]
    };

    let mut cursor = 0usize;
    for (first, count) in index_pairs {
        *total_entries = total_entries.saturating_add(count);
        if *total_entries > config.max_xref_entries() {
            return Err(PdfError::LimitExceeded {
                kind: LimitKind::XrefEntries,
                limit: config.max_xref_entries(),
            });
        }
        for i in 0..count {
            if cursor.saturating_add(row_size) > decoded.len() {
                break;
            }
            let entry_type = if w0 == 0 {
                1u64
            } else {
                read_be_uint(&decoded[cursor..cursor + w0])
            };
            let f1 = read_be_uint(&decoded[cursor + w0..cursor + w0 + w1]);
            let f2 = read_be_uint(&decoded[cursor + w0 + w1..cursor + row_size]);
            cursor += row_size;

            let obj_num = u32::try_from(first.saturating_add(i)).unwrap_or(u32::MAX);
            match entry_type {
                0 => {
                    entries.insert(ObjectId::new(obj_num, 0), XrefEntry::Free);
                }
                1 => {
                    if f1 > 0
                        && let Ok(off) = usize::try_from(f1)
                    {
                        let gen_num = u16::try_from(f2).unwrap_or(0);
                        entries
                            .entry(ObjectId::new(obj_num, gen_num))
                            .or_insert(XrefEntry::Uncompressed { offset: off });
                    }
                }
                2 => {
                    if let (Ok(stm), Ok(idx)) = (u32::try_from(f1), usize::try_from(f2)) {
                        entries
                            .entry(ObjectId::new(obj_num, 0))
                            .or_insert(XrefEntry::Compressed {
                                obj_stm: stm,
                                index: idx,
                            });
                    }
                }
                _ => {
                    // ISO 32000-1 §7.5.8.3: unknown entry types treated as null.
                }
            }
        }
    }

    streams.xrefs.insert(
        offset,
        CachedStream {
            bytes: decoded,
            remaining: None,
        },
    );
    Ok(header)
}

fn read_be_uint(bytes: &[u8]) -> u64 {
    let mut val = 0u64;
    for &b in bytes {
        val = (val << 8) | u64::from(b);
    }
    val
}

fn parse_obj_header_prefix(data: &[u8], start: usize) -> Option<(u32, u16, usize)> {
    let mut pos = start;
    skip_ws_and_comments(data, &mut pos);
    let (num, p1) = scan_usize_token(data, pos)?;
    let mut p2 = p1;
    skip_ws_and_comments(data, &mut p2);
    let (generation, p3) = scan_usize_token(data, p2)?;
    let mut p4 = p3;
    skip_ws_and_comments(data, &mut p4);
    if data.get(p4..p4 + 3) != Some(b"obj") {
        return None;
    }
    let after = p4 + 3;
    if let Some(&next) = data.get(after)
        && !is_pdf_whitespace(next)
        && !is_pdf_delimiter(next)
    {
        return None;
    }
    let num_u32 = u32::try_from(num).ok()?;
    let gen_u16 = u16::try_from(generation).ok()?;
    Some((num_u32, gen_u16, after))
}

fn parse_indirect_object_at<'a>(
    data: &'a [u8],
    offset: usize,
    max_nesting_depth: usize,
    count: &mut lexer::ValueCounter,
) -> Option<ParsedIndirect<'a>> {
    let (num, generation, mut pos) = parse_obj_header_prefix(data, offset)?;
    skip_ws_and_comments(data, &mut pos);

    let (header, raw_element, next_pos) = if data.get(pos..pos + 2) == Some(b"<<") {
        let (hdr, consumed) = lexer::header_counted(&data[pos..], max_nesting_depth, count).ok()?;
        (hdr, None, pos + consumed)
    } else if data.get(pos) == Some(&b'[') {
        let (el, end) = lexer::element_counted(data, pos, max_nesting_depth, count)?;
        let hdr = match &el {
            Element::Array(items) => Header::from_entries(
                items
                    .iter()
                    .enumerate()
                    .map(|(i, e)| (i.to_string(), e.clone()))
                    .collect(),
            ),
            _ => Header::new(),
        };
        (hdr, Some(el), end)
    } else if let Some((el, end)) = lexer::element_counted(data, pos, max_nesting_depth, count) {
        (Header::new(), Some(el), end)
    } else {
        (Header::new(), None, pos)
    };

    pos = next_pos;
    skip_ws_and_comments(data, &mut pos);

    let mut scan_end = pos;
    let raw_stream = if data.get(pos..pos + 6) == Some(b"stream") {
        let mut s_start = pos + 6;
        // ISO 32000-1 §7.3.8.1: `stream` followed by CRLF or LF (some generators emit CR).
        if data.get(s_start..s_start + 2) == Some(b"\r\n") {
            s_start += 2;
        } else if matches!(data.get(s_start), Some(b'\n' | b'\r')) {
            s_start += 1;
        }

        // Locate `endstream`, preferring `/Length` hint if valid so binary payloads containing
        // literal "endstream" don't truncate early when Length is accurate.
        let (s_end, end) = find_stream_end(data, s_start, header.get("Length").as_usize());
        scan_end = end;
        Some(&data[s_start..s_end])
    } else {
        None
    };

    Some(ParsedIndirect {
        id: ObjectId::new(num, generation),
        scan_end,
        header,
        raw_element,
        raw_stream,
    })
}

fn find_stream_end(data: &[u8], start: usize, direct_length: Option<usize>) -> (usize, usize) {
    if let Some(len) = direct_length
        && let Some(candidate_end) = start.checked_add(len)
        && candidate_end <= data.len()
    {
        let mut check = candidate_end;
        // Allow optional EOL whitespace before `endstream`.
        while check - candidate_end < 8 && check < data.len() && matches!(data[check], b'\r' | b'\n' | b' ') {
            check += 1;
        }
        if data.get(check..check + 9) == Some(b"endstream") {
            return (candidate_end, check + 9);
        }
    }

    if let Some(rel_end) = find_subslice(&data[start..], b"endstream") {
        let mut end = start + rel_end;
        // Strip single trailing EOL immediately before `endstream`.
        if end >= start + 2 && &data[end - 2..end] == b"\r\n" {
            end -= 2;
        } else if end > start && matches!(data[end - 1], b'\n' | b'\r') {
            end -= 1;
        }
        (end, start + rel_end + 9)
    } else if let Some(rel_end) = find_subslice(&data[start..], b"endobj") {
        (start + rel_end, data.len())
    } else {
        (data.len(), data.len())
    }
}

fn slice_stream_by_length(raw: &[u8], length_hint: Option<usize>) -> &[u8] {
    if let Some(len) = length_hint
        && len > 0
        && len < raw.len()
    {
        &raw[..len]
    } else {
        raw
    }
}

type Resolver<'a> = dyn Fn(ObjectId) -> Option<(Option<&'a Element>, &'a Header)> + 'a;
fn resolved_value<'a>(el: &'a Element, resolve: &Resolver<'a>) -> Option<&'a Element> {
    if let Element::XRef(id) = el {
        resolve(*id)?.0
    } else {
        Some(el)
    }
}
fn resolved_dict<'a>(el: &'a Element, resolve: &Resolver<'a>) -> Option<&'a Header> {
    if let Element::XRef(id) = el {
        let (value, h) = resolve(*id)?;
        value.is_none().then_some(h)
    } else {
        el.as_dict()
    }
}
fn extract_filter_names<'a>(
    header: &'a Header,
    resolve: &Resolver<'a>,
    config: &Config,
    total: &mut usize,
) -> Result<Vec<String>, PdfError> {
    let mut names = Vec::new();
    match resolved_value(header.get("Filter"), resolve) {
        Some(Element::Name(name)) => names.push(name.clone()),
        Some(Element::Array(items)) => {
            for item in items.iter().take(65) {
                if let Some(name) = resolved_value(item, resolve).and_then(Element::as_name) {
                    if item.as_xref().is_some() {
                        *total = total.saturating_add(name.len());
                        if *total > config.max_total_decoded_bytes() {
                            return Err(PdfError::LimitExceeded {
                                kind: LimitKind::TotalDecodedBytes,
                                limit: config.max_total_decoded_bytes(),
                            });
                        }
                    }
                    names.push(name.to_owned());
                }
            }
        }
        _ => {}
    }
    Ok(names)
}
fn extract_decode_parms<'a>(
    header: &'a Header,
    resolve: &Resolver<'a>,
    cache: &mut HashMap<ObjectId, Option<DecodeParams>>,
) -> Vec<Option<DecodeParams>> {
    let el = header.get("DecodeParms");
    let mut get = |v: &'a Element| {
        let parse = || resolved_dict(v, resolve).map(header_to_decode_params);
        match v.as_xref() {
            Some(id) => *cache.entry(id).or_insert_with(parse),
            None => parse(),
        }
    };
    if let Some(dict) = get(el) {
        return vec![Some(dict)];
    }
    match resolved_value(el, resolve) {
        Some(Element::Array(items)) => items.iter().take(65).map(get).collect(),
        _ => Vec::new(),
    }
}
fn header_to_decode_params(dict: &Header) -> DecodeParams {
    let mut p = DecodeParams::default();
    if let Some(v) = dict.get("Predictor").as_usize() {
        p.predictor = u32::try_from(v).unwrap_or(1);
    }
    if let Some(v) = dict.get("Colors").as_usize() {
        p.colors = u32::try_from(v).unwrap_or(1);
    }
    if let Some(v) = dict.get("BitsPerComponent").as_usize() {
        p.bits_per_component = u32::try_from(v).unwrap_or(8);
    }
    if let Some(v) = dict.get("Columns").as_usize() {
        p.columns = v;
    }
    if let Some(v) = dict.get("EarlyChange").as_usize() {
        p.early_change = u8::try_from(v).unwrap_or(1);
    }
    p
}

fn large_image(header: &Header, limit: usize) -> bool {
    let channels = match header.get("ColorSpace").as_name() {
        Some("DeviceRGB") => 3,
        Some("DeviceCMYK") => 4,
        _ => 1,
    };
    let bits = header.get("BitsPerComponent").as_usize().unwrap_or_default();
    let width = header.get("Width").as_usize().unwrap_or_default();
    let height = header.get("Height").as_usize().unwrap_or_default();
    limit > 0
        && width
            .saturating_mul(height)
            .saturating_mul(channels)
            .saturating_mul(bits)
            > limit.saturating_mul(8)
}

fn apply_filter_chain(
    raw: &[u8],
    filters: &[String],
    parms: &[Option<DecodeParams>],
    config: &Config,
    streams: &mut Streams,
) -> Result<(Vec<u8>, usize), PdfError> {
    let total_decoded_bytes = &mut streams.decoded;
    if filters.len() > 64 || parms.len() > 64 {
        return Err(PdfError::LimitExceeded {
            kind: LimitKind::Filters,
            limit: 64,
        });
    }
    if filters.is_empty() {
        if config.max_total_decoded_bytes() > 0 {
            let next_total = total_decoded_bytes.saturating_add(raw.len());
            if next_total > config.max_total_decoded_bytes() {
                return Err(PdfError::LimitExceeded {
                    kind: LimitKind::TotalDecodedBytes,
                    limit: config.max_total_decoded_bytes(),
                });
            }
            *total_decoded_bytes = next_total;
        }
        return Ok((raw.to_vec(), 0));
    }

    streams.input.reserve(raw.len())?;
    let mut current = raw.to_vec();
    let mut remaining = filters.len();

    for (idx, filter) in filters.iter().enumerate() {
        if FilterHelper::is_unimplemented_filter(filter) {
            if !config.ignore_missing_filter_decoders() {
                return Err(PdfError::UnsupportedFilter(filter.clone()));
            }
            remaining = idx;
            break;
        }

        let (single_limit, capped_by_total) = effective_stream_limit(config, *total_decoded_bytes)?;
        let param = parms.get(idx).copied().flatten();

        let mut attempted = 0;
        let result = FilterHelper::counted_filter_with_params(
            filter,
            &current,
            single_limit,
            param,
            &mut attempted,
            &mut streams.input,
        );
        *total_decoded_bytes = total_decoded_bytes.saturating_add(attempted);
        if *total_decoded_bytes > config.max_total_decoded_bytes() {
            return Err(PdfError::LimitExceeded {
                kind: LimitKind::TotalDecodedBytes,
                limit: config.max_total_decoded_bytes(),
            });
        }
        match result {
            Ok(decoded) => {
                if config.max_total_decoded_bytes() > 0 {
                    let next_total =
                        total_decoded_bytes.saturating_add(decoded.len().saturating_sub(attempted));
                    if next_total > config.max_total_decoded_bytes() {
                        return Err(PdfError::LimitExceeded {
                            kind: LimitKind::TotalDecodedBytes,
                            limit: config.max_total_decoded_bytes(),
                        });
                    }
                    *total_decoded_bytes = next_total;
                }
                current = decoded;
            }
            Err(PdfError::LimitExceeded { kind, limit }) => {
                if capped_by_total {
                    return Err(PdfError::LimitExceeded {
                        kind: LimitKind::TotalDecodedBytes,
                        limit: config.max_total_decoded_bytes(),
                    });
                }
                return Err(PdfError::LimitExceeded { kind, limit });
            }
            Err(err) => {
                if !config.ignore_filter_decoding_errors() {
                    return Err(err);
                }
                remaining = idx;
                break;
            }
        }
    }

    Ok((current, remaining))
}

fn effective_stream_limit(config: &Config, total_decoded_bytes: usize) -> Result<(usize, bool), PdfError> {
    let per_stream = config.decode_memory_limit();
    let total_cap = config.max_total_decoded_bytes();
    if total_cap > 0 {
        let Some(remaining_budget) = total_cap.checked_sub(total_decoded_bytes) else {
            return Err(PdfError::LimitExceeded {
                kind: LimitKind::TotalDecodedBytes,
                limit: total_cap,
            });
        };
        if remaining_budget == 0 {
            return Err(PdfError::LimitExceeded {
                kind: LimitKind::TotalDecodedBytes,
                limit: total_cap,
            });
        }
        if per_stream == 0 || remaining_budget < per_stream {
            Ok((remaining_budget, true))
        } else {
            Ok((per_stream, false))
        }
    } else {
        Ok((per_stream, false))
    }
}

#[allow(clippy::too_many_arguments)]
fn expand_obj_stm(
    count: &mut lexer::ValueCounter,
    stm_id: ObjectId,
    header: &Header,
    bytes: &[u8],
    compressed_ids: &HashMap<ObjectId, (u32, usize)>,
    config: &Config,
    object_map: &mut HashMap<ObjectId, RawParsedObject>,
    object_order: &mut Vec<ObjectId>,
) -> Result<(), PdfError> {
    let Some(first) = header.get("First").as_usize() else {
        return Ok(());
    };
    let Some(n) = header.get("N").as_usize() else {
        return Ok(());
    };
    if first > bytes.len() || n == 0 {
        return Ok(());
    }
    if n > config.max_objects() {
        return Err(PdfError::LimitExceeded {
            kind: LimitKind::Objects,
            limit: config.max_objects(),
        });
    }

    let prefix = &bytes[..first];
    let mut pos = 0usize;
    let mut entries: Vec<(u32, usize, usize)> = Vec::with_capacity(n.min(4096));

    for order in 0..n {
        skip_ws_and_comments(prefix, &mut pos);
        let Some((obj_num_usize, p1)) = scan_usize_token(prefix, pos) else {
            break;
        };
        let mut p2 = p1;
        skip_ws_and_comments(prefix, &mut p2);
        let Some((rel_offset, p3)) = scan_usize_token(prefix, p2) else {
            break;
        };
        pos = p3;
        if let Ok(obj_num) = u32::try_from(obj_num_usize) {
            entries.push((obj_num, rel_offset, order));
        }
    }

    // Sort by relative offset so slices are well-ordered.
    entries.sort_by_key(|&(_, off, _)| off);

    let exact: HashSet<_> = entries
        .iter()
        .filter_map(|&(num, _, order)| {
            let id = ObjectId::new(num, 0);
            (compressed_ids.get(&id) == Some(&(stm_id.num, order))).then_some(id)
        })
        .collect();
    for (idx, &(obj_num, rel_offset, order)) in entries.iter().enumerate() {
        count.check()?;
        let Some(abs_start) = first.checked_add(rel_offset) else {
            continue;
        };
        if abs_start >= bytes.len() {
            continue;
        }
        let abs_end = entries
            .get(idx + 1)
            .and_then(|&(_, next_off, _)| first.checked_add(next_off))
            .map_or(bytes.len(), |end| end.min(bytes.len()));
        if abs_end <= abs_start {
            continue;
        }

        let id = ObjectId::new(obj_num, 0);
        // If XRef explicitly maps this object to another stream or newer uncompressed revision,
        // avoid clobbering it.
        if object_map.contains_key(&id) {
            continue;
        }
        if compressed_ids.get(&id).map(|p| p.0) != Some(stm_id.num)
            || (exact.contains(&id) && compressed_ids[&id].1 != order)
        {
            continue;
        }

        if object_map.len() >= config.max_objects() {
            return Err(PdfError::LimitExceeded {
                kind: LimitKind::Objects,
                limit: config.max_objects(),
            });
        }

        let slice = &bytes[abs_start..abs_end];
        let mut s_pos = 0usize;
        skip_ws_and_comments(slice, &mut s_pos);
        let obj_header = if slice.get(s_pos..s_pos + 2) == Some(b"<<") {
            match lexer::header_counted(&slice[s_pos..], config.max_nesting_depth(), count) {
                Ok((h, _)) => h,
                Err(_) => continue,
            }
        } else if let Some((el, _)) = lexer::element_counted(slice, s_pos, config.max_nesting_depth(), count)
        {
            match &el {
                Element::Array(items) => Header::from_entries(
                    items
                        .iter()
                        .enumerate()
                        .map(|(i, e)| (i.to_string(), e.clone()))
                        .collect(),
                ),
                _ => Header::new(),
            }
        } else {
            continue;
        };

        object_order.push(id);
        object_map.insert(
            id,
            RawParsedObject {
                id,
                header: obj_header,
                content: Some(Vec::new()),
                remaining_filters: None,
            },
        );
    }

    Ok(())
}

fn scan_usize_token(data: &[u8], start: usize) -> Option<(usize, usize)> {
    let mut end = start;
    while end < data.len() && data[end].is_ascii_digit() {
        end += 1;
    }
    if end == start {
        return None;
    }
    let s = std::str::from_utf8(&data[start..end]).ok()?;
    let val = s.parse::<usize>().ok()?;
    Some((val, end))
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn rfind_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).rposition(|w| w == needle)
}

#[test]
fn object_stream_order() {
    let mut header = Header::new();
    header.set("N", Element::Numeric(2.0));
    header.set("First", Element::Numeric(8.0));
    let mut objects = HashMap::new();
    let mut order = Vec::new();
    let owners = HashMap::from([(ObjectId::new(5, 0), (1, 0)), (ObjectId::new(6, 0), (1, 1))]);
    assert!(
        expand_obj_stm(
            &mut lexer::ValueCounter::new(700_000),
            ObjectId::new(1, 0),
            &header,
            b"5 0 6 0 << /A 1 >>",
            &owners,
            &Config::new(),
            &mut objects,
            &mut order
        )
        .is_ok()
    );
    assert_eq!(order, vec![ObjectId::new(6, 0)]);
}

#[test]
fn object_stream_index() {
    let mut header = Header::new();
    header.set("N", Element::Numeric(2.0));
    header.set("First", Element::Numeric(9.0));
    let mut objects = HashMap::new();
    let id = ObjectId::new(5, 0);
    assert!(
        expand_obj_stm(
            &mut lexer::ValueCounter::new(100),
            ObjectId::new(1, 0),
            &header,
            b"5 0 5 11 << /A 1 >> << /A 2 >>",
            &HashMap::from([(id, (1, 1))]),
            &Config::new(),
            &mut objects,
            &mut Vec::new()
        )
        .is_ok()
    );
    assert_eq!(objects[&id].header.get("A"), &Element::Numeric(2.0));
}

#[test]
fn section_allowance() {
    let mut values = lexer::ValueCounter::new(10);
    assert!(values.scan(256 << 20).is_ok());
    assert!(matches!(
        values.scan(1),
        Err(PdfError::LimitExceeded {
            kind: LimitKind::XRefScanBytes,
            ..
        })
    ));
    let (end, read) = find_stream_end(b"abc            endstream", 0, Some(3));
    assert_eq!((end, read), (15, 24));
}
