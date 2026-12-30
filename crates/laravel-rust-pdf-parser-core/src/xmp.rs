//! Safe, bounded XMP RDF/XML metadata extractor per ISO 16684-1.
//!
//! Disables DTD and external entity resolution completely (preventing XXE and billion-laughs
//! attacks) and enforces configurable byte, depth, and node caps.
//!
//! PHP equivalent: `Document::extractXMPMetadata(string $content)`.

use std::collections::BTreeMap;

use crate::config::Config;
use crate::element::MetadataValue;
use crate::error::{LimitKind, PdfError};

/// Extracts XMP metadata properties from an XML packet stream.
///
/// Malformed XML is silently ignored (returning an empty map) to match PHP's behaviour, while
/// configured security bounds (`max_xmp_bytes`, `max_xmp_depth`, `max_xmp_nodes`) return
/// [`PdfError::LimitExceeded`].
pub fn extract_xmp_metadata(
    input: &[u8],
    config: &Config,
) -> Result<BTreeMap<String, MetadataValue>, PdfError> {
    read_packet(input, config, &mut 0)
}
pub(crate) fn read_packet(
    input: &[u8],
    config: &Config,
    nodes: &mut usize,
) -> Result<BTreeMap<String, MetadataValue>, PdfError> {
    if input.is_empty() {
        return Ok(BTreeMap::new());
    }
    if config.max_xmp_bytes() > 0 && input.len() > config.max_xmp_bytes() {
        return Err(PdfError::LimitExceeded {
            kind: LimitKind::XmpBytes,
            limit: config.max_xmp_bytes(),
        });
    }

    let Ok(xml) = std::str::from_utf8(input) else {
        return Ok(BTreeMap::new());
    };

    let parsed = match parse_xmp_xml(xml, config, nodes) {
        Ok(Some(map)) => map,
        Ok(None) => return Ok(BTreeMap::new()),
        Err(err) => return Err(err),
    };

    // Only keep packets whose `dc:format` is absent or `"application/pdf"` (SPEC §3.5).
    if let Some(fmt) = parsed.get("dc:format")
        && fmt.as_str() != Some("application/pdf")
    {
        return Ok(BTreeMap::new());
    }

    Ok(parsed)
}

#[derive(Debug)]
struct ElementFrame {
    /// Original lowercased tag name for well-formedness matching.
    tag: String,
    /// Whether this tag is a transparent wrapper (`x:*` or `rdf:*` other than `rdf:li`).
    skip: bool,
    /// Whether this tag is an `rdf:li` list item.
    is_li: bool,
    /// Whether this element encountered at least one child element tag (container vs leaf).
    has_child_elements: bool,
    /// Accumulated non-whitespace text content.
    text: String,
    /// Named child properties.
    children_map: BTreeMap<String, MetadataValue>,
    /// Collected `rdf:li` items.
    list_items: Vec<MetadataValue>,
}

/// Parses XMP XML into a property map; returns `Ok(None)` on malformed XML or DTD declarations.
fn parse_xmp_xml(
    xml: &str,
    config: &Config,
    nodes: &mut usize,
) -> Result<Option<BTreeMap<String, MetadataValue>>, PdfError> {
    let bytes = xml.as_bytes();
    let mut pos = 0usize;
    let mut root_map = BTreeMap::new();
    let mut stack: Vec<ElementFrame> = Vec::new();
    let mut total_nodes = 0usize;

    while pos < bytes.len() {
        if bytes[pos] == b'<' {
            // Processing instruction `<?...?>`
            if bytes[pos..].starts_with(b"<?") {
                let Some(rel_end) = find_bytes(&bytes[pos + 2..], b"?>") else {
                    return Ok(None);
                };
                pos = pos + 2 + rel_end + 2;
                continue;
            }
            // Comment `<!--...-->`
            if bytes[pos..].starts_with(b"<!--") {
                let Some(rel_end) = find_bytes(&bytes[pos + 4..], b"-->") else {
                    return Ok(None);
                };
                pos = pos + 4 + rel_end + 3;
                continue;
            }
            // CDATA `<![CDATA[...]]>`
            if bytes[pos..].starts_with(b"<![CDATA[") {
                let Some(rel_end) = find_bytes(&bytes[pos + 9..], b"]]>") else {
                    return Ok(None);
                };
                let cdata = &xml[pos + 9..pos + 9 + rel_end];
                if let Some(top) = stack.last_mut()
                    && !cdata.trim().is_empty()
                {
                    top.text.push_str(cdata);
                }
                pos = pos + 9 + rel_end + 3;
                continue;
            }
            // DTD / ENTITY declaration: reject cleanly (no XXE / billion-laughs).
            if bytes[pos..].starts_with(b"<!") {
                return Ok(None);
            }
            // Closing tag `</name>`
            if bytes[pos..].starts_with(b"</") {
                let Some(rel_end) = bytes[pos + 2..].iter().position(|&b| b == b'>') else {
                    return Ok(None);
                };
                let close_name = xml[pos + 2..pos + 2 + rel_end].trim().to_ascii_lowercase();
                pos = pos + 2 + rel_end + 1;

                let Some(frame) = stack.pop() else {
                    return Ok(None);
                };
                if frame.tag != close_name {
                    return Ok(None);
                }
                deliver_frame(frame, &mut stack, &mut root_map);
                continue;
            }

            // Opening tag `<name attrs...>` or self-closing `<name attrs.../>`
            let Some(StartTag {
                name: tag_name,
                attrs,
                self_closing,
                next_pos,
            }) = parse_start_tag(xml, pos, config.max_xmp_nodes().saturating_sub(total_nodes))
            else {
                return Ok(None);
            };
            pos = next_pos;

            total_nodes += 1 + attrs.len();
            *nodes += 1;
            if *nodes > config.max_total_xmp_nodes() {
                return Err(PdfError::LimitExceeded {
                    kind: LimitKind::TotalXmpNodes,
                    limit: config.max_total_xmp_nodes(),
                });
            }
            if config.max_xmp_nodes() > 0 && total_nodes > config.max_xmp_nodes() {
                return Err(PdfError::LimitExceeded {
                    kind: LimitKind::XmpNodes,
                    limit: config.max_xmp_nodes(),
                });
            }

            let next_depth = stack.len() + 1;
            if config.max_xmp_depth() > 0 && next_depth > config.max_xmp_depth() {
                return Err(PdfError::LimitExceeded {
                    kind: LimitKind::XmpDepth,
                    limit: config.max_xmp_depth(),
                });
            }

            let lower_tag = tag_name.to_ascii_lowercase();
            let is_li = lower_tag == "rdf:li";
            let skip = lower_tag.starts_with("x:") || (lower_tag.starts_with("rdf:") && !is_li);

            // Collect attribute-form XMP properties on `rdf:Description` (excluding xmlns/xml/rdf).
            let mut attr_map = BTreeMap::new();
            if lower_tag == "rdf:description" {
                for (k, v) in attrs {
                    let lk = k.to_ascii_lowercase();
                    if lk == "xmlns"
                        || lk.starts_with("xmlns:")
                        || lk.starts_with("xml:")
                        || lk.starts_with("rdf:")
                        || lk.starts_with("x:")
                    {
                        continue;
                    }
                    crate::budget::charge(nodes, 1, config.max_total_xmp_nodes(), LimitKind::TotalXmpNodes)?;
                    let trimmed = v.trim();
                    if !trimmed.is_empty() {
                        attr_map.insert(lk, MetadataValue::String(trimmed.to_owned()));
                    }
                }
            }

            if let Some(parent) = stack.last_mut() {
                parent.has_child_elements = true;
            }

            let frame = ElementFrame {
                tag: lower_tag,
                skip,
                is_li,
                has_child_elements: false,
                text: String::new(),
                children_map: attr_map,
                list_items: Vec::new(),
            };

            if self_closing {
                deliver_frame(frame, &mut stack, &mut root_map);
            } else {
                stack.push(frame);
            }
        } else {
            // Text node until next `<`.
            let rel_end = bytes[pos..]
                .iter()
                .position(|&b| b == b'<')
                .unwrap_or(bytes.len() - pos);
            let raw_text = &xml[pos..pos + rel_end];
            pos += rel_end;
            if let Some(top) = stack.last_mut() {
                let decoded = decode_xml_entities(raw_text);
                if !decoded.trim().is_empty() {
                    top.text.push_str(decoded.trim());
                }
            }
        }
    }

    // Unclosed tags mean malformed XML -> ignore silently.
    if !stack.is_empty() {
        return Ok(None);
    }

    Ok(Some(root_map))
}

fn deliver_frame(
    mut frame: ElementFrame,
    stack: &mut [ElementFrame],
    root_map: &mut BTreeMap<String, MetadataValue>,
) {
    if frame.skip {
        // Transparent wrapper: merge children_map and list_items into parent (or root).
        if let Some(parent) = stack.last_mut() {
            for (k, v) in frame.children_map {
                parent.children_map.insert(k, v);
            }
            parent.list_items.extend(frame.list_items);
        } else {
            for (k, v) in frame.children_map {
                root_map.insert(k, v);
            }
        }
        return;
    }

    let value_opt = finalize_frame_value(&mut frame);
    let Some(value) = value_opt else {
        return;
    };

    if frame.is_li {
        if let Some(parent) = stack.last_mut() {
            parent.list_items.push(value);
        }
        return;
    }

    if let Some(parent) = stack.last_mut() {
        parent.children_map.insert(frame.tag, value);
    } else {
        root_map.insert(frame.tag, value);
    }
}

fn finalize_frame_value(frame: &mut ElementFrame) -> Option<MetadataValue> {
    if !frame.list_items.is_empty() {
        if frame.list_items.len() == 1
            && let MetadataValue::String(ref s) = frame.list_items[0]
        {
            return Some(MetadataValue::String(s.clone()));
        }
        return Some(MetadataValue::Array(std::mem::take(&mut frame.list_items)));
    }
    if !frame.children_map.is_empty() {
        return Some(MetadataValue::Map(std::mem::take(&mut frame.children_map)));
    }
    if !frame.text.is_empty() {
        return Some(MetadataValue::String(std::mem::take(&mut frame.text)));
    }
    if frame.has_child_elements {
        return Some(MetadataValue::String(String::new()));
    }
    None
}

struct StartTag {
    name: String,
    attrs: Vec<(String, String)>,
    self_closing: bool,
    next_pos: usize,
}

fn parse_start_tag(xml: &str, start: usize, remaining: usize) -> Option<StartTag> {
    let bytes = xml.as_bytes();
    if bytes.get(start) != Some(&b'<') {
        return None;
    }
    let mut pos = start + 1;
    let name_start = pos;
    while pos < bytes.len() && !bytes[pos].is_ascii_whitespace() && bytes[pos] != b'>' && bytes[pos] != b'/' {
        pos += 1;
    }
    if pos == name_start {
        return None;
    }
    let tag_name = xml[name_start..pos].to_owned();
    let mut attrs = Vec::new();

    loop {
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() {
            return None;
        }
        if bytes[pos] == b'>' {
            return Some(StartTag {
                name: tag_name,
                attrs,
                self_closing: false,
                next_pos: pos + 1,
            });
        }
        if bytes[pos] == b'/' && bytes.get(pos + 1) == Some(&b'>') {
            return Some(StartTag {
                name: tag_name,
                attrs,
                self_closing: true,
                next_pos: pos + 2,
            });
        }

        // Parse attribute name.
        let attr_start = pos;
        while pos < bytes.len()
            && !bytes[pos].is_ascii_whitespace()
            && bytes[pos] != b'='
            && bytes[pos] != b'>'
            && bytes[pos] != b'/'
        {
            pos += 1;
        }
        if pos == attr_start {
            return None;
        }
        let attr_name = xml[attr_start..pos].to_owned();

        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if bytes.get(pos) != Some(&b'=') {
            return None;
        }
        pos += 1;
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        let &quote = bytes.get(pos)?;
        if quote != b'"' && quote != b'\'' {
            return None;
        }
        pos += 1;
        let val_start = pos;
        while pos < bytes.len() && bytes[pos] != quote {
            pos += 1;
        }
        if pos >= bytes.len() {
            return None;
        }
        let val = decode_xml_entities(&xml[val_start..pos]);
        pos += 1;
        attrs.push((attr_name, val));
        if attrs.len() >= remaining {
            return Some(StartTag {
                name: tag_name,
                attrs,
                self_closing: true,
                next_pos: pos,
            });
        }
    }
}

/// Decodes only the 5 XML predefined entities and numeric character references (never DTD entities).
fn decode_xml_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp_idx) = rest.find('&') {
        out.push_str(&rest[..amp_idx]);
        let after_amp = &rest[amp_idx + 1..];
        if let Some(semi_idx) = after_amp.as_bytes().iter().take(32).position(|&b| b == b';') {
            let entity = &after_amp[..semi_idx];
            match entity {
                "amp" => out.push('&'),
                "lt" => out.push('<'),
                "gt" => out.push('>'),
                "quot" => out.push('"'),
                "apos" => out.push('\''),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    if let Ok(cp) = u32::from_str_radix(&entity[2..], 16)
                        && let Some(ch) = char::from_u32(cp)
                    {
                        out.push(ch);
                    }
                }
                _ if entity.starts_with('#') => {
                    if let Ok(cp) = entity[1..].parse::<u32>()
                        && let Some(ch) = char::from_u32(cp)
                    {
                        out.push(ch);
                    }
                }
                _ => {
                    // Unknown entity: keep literally without expanding.
                    out.push('&');
                    out.push_str(entity);
                    out.push(';');
                }
            }
            rest = &after_amp[semi_idx + 1..];
        } else {
            out.push('&');
            rest = after_amp;
        }
    }
    out.push_str(rest);
    out
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}
