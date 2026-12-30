use crate::lexer::{is_pdf_delimiter, is_pdf_whitespace, scan_literal_string};
use crate::{LimitKind, PdfError};
#[derive(Clone, Debug, Default)]
pub(crate) struct WorkBudget {
    pub values: usize,
    pub forms: usize,
    pub text: usize,
}
pub(crate) fn charge(used: &mut usize, n: usize, limit: usize, kind: LimitKind) -> Result<(), PdfError> {
    let next = used.saturating_add(n);
    if next > limit {
        return Err(PdfError::LimitExceeded { kind, limit });
    }
    *used = next;
    Ok(())
}
impl WorkBudget {
    pub fn scan(&mut self, data: &[u8], header: bool) -> Result<(), PdfError> {
        let mut i = 0;
        let mut marked = 0usize;
        while i < data.len() {
            let ch = data[i];
            if is_pdf_whitespace(ch) {
                i += 1;
                continue;
            }
            if ch == b'%' {
                while i < data.len() && !matches!(data[i], b'\r' | b'\n') {
                    i += 1;
                }
                continue;
            }
            let start = i;
            i += 1;
            if ch == b'(' {
                if let Some((_, end)) = scan_literal_string(data, start) {
                    i = end;
                } else {
                    break;
                }
            } else if !is_pdf_delimiter(ch) {
                while i < data.len() && !is_pdf_whitespace(data[i]) && !is_pdf_delimiter(data[i]) {
                    i += 1;
                }
            }
            let name = start > 0 && data[start - 1] == b'/';
            match &data[start..i] {
                b"stream" if header && !name => break,
                b"BDC" | b"BMC" if !header && !name => charge(&mut marked, 1, 256, LimitKind::Values)?,
                b"EMC" if !name => marked = marked.saturating_sub(1),
                _ => {}
            }
            charge(&mut self.values, 1, 750_000, LimitKind::Values)?;
        }
        Ok(())
    }
}

// Deep details resolve each reference to the immediate fields of its target.
impl WorkBudget {
    pub fn details(&mut self, doc: &crate::Document) -> Result<(), PdfError> {
        use crate::element::Element;
        let mut sizes = std::collections::HashMap::new();
        for obj in doc.get_objects() {
            let bytes: usize = obj
                .header()
                .elements()
                .iter()
                .map(|(key, value)| {
                    key.len()
                        + match value {
                            Element::Name(s) => s.len(),
                            Element::String(s) => s.len(),
                            _ => 0,
                        }
                })
                .sum();
            sizes.insert(obj.id(), (obj.header().len(), bytes));
        }
        let mut bytes = 0;
        for obj in doc.get_objects() {
            let mut stack: Vec<_> = obj.header().elements().iter().map(|(_, v)| v).collect();
            while let Some(el) = stack.pop() {
                match el {
                    Element::XRef(id) => {
                        if let Some(&(n, size)) = sizes.get(id) {
                            charge(&mut self.values, n, 750_000, LimitKind::Values)?;
                            charge(&mut bytes, size, 128 * 1024 * 1024, LimitKind::TotalDecodedBytes)?;
                        }
                    }
                    Element::Array(items) => stack.extend(items),
                    Element::Dict(h) => stack.extend(h.elements().iter().map(|(_, v)| v)),
                    _ => {}
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn value_allowance() {
        let mut b = WorkBudget {
            values: 749_999,
            ..Default::default()
        };
        assert!(b.scan(b"(first value)", false).is_ok());
        assert!(matches!(
            b.scan(b"next", false),
            Err(PdfError::LimitExceeded { .. })
        ));
    }
    #[test]
    fn marked_content_levels() {
        assert!(matches!(
            WorkBudget::default().scan(&b"/Tag BMC ".repeat(257), false),
            Err(PdfError::LimitExceeded { .. })
        ));
    }
}
