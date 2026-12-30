use crate::{LimitKind, PdfError};
#[derive(Clone, Debug, Default)]
pub(crate) struct WorkBudget {
    pub checked: std::collections::HashSet<usize>,
    pub references: usize,
    pub forms: usize,
    pub seen: std::collections::HashSet<crate::element::ObjectId>,
}
pub(crate) fn charge(used: &mut usize, n: usize, limit: usize, kind: LimitKind) -> Result<(), PdfError> {
    let next = used.saturating_add(n);
    if next > limit {
        return Err(PdfError::LimitExceeded { kind, limit });
    }
    *used = next;
    Ok(())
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
        let mut expanded = 0;
        for obj in doc.get_objects() {
            let mut stack: Vec<_> = obj.header().elements().iter().map(|(_, v)| v).collect();
            while let Some(el) = stack.pop() {
                match el {
                    Element::XRef(id) => {
                        if let Some(&(n, size)) = sizes.get(id) {
                            charge(&mut expanded, n, 8_000_000, LimitKind::Values)?;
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

use std::cell::Cell;
#[derive(Default)]
pub(crate) struct Extraction {
    pub tokens: Cell<usize>,
    config: crate::Config,
    pub scanned: Cell<usize>,
    pub forms: Cell<usize>,
    decoded: Cell<usize>,
    pub bytes: Cell<usize>,
    pub lookahead: Cell<usize>,
}
impl Extraction {
    pub fn new(cfg: &crate::Config) -> Self {
        Self {
            config: cfg.clone(),
            ..Self::default()
        }
    }
    pub fn limit(&self) -> usize {
        self.config.max_page_tokens()
    }
    pub fn decode(&self, n: usize) -> bool {
        Self::add(&self.decoded, n, self.config.max_text_decode_bytes())
    }
    pub fn scan_limit(&self) -> usize {
        self.config.max_scan_bytes()
    }
    pub fn inline_limit(&self) -> usize {
        self.config.max_inline_bytes()
    }
    pub fn form_limit(&self) -> usize {
        self.config.max_forms()
    }
    pub fn finish(&self, s: String) -> Result<String, PdfError> {
        self.bytes.set(self.bytes.get().max(s.len()));
        self.check()?;
        Ok(s)
    }
    pub fn add(counter: &Cell<usize>, n: usize, limit: usize) -> bool {
        let next = counter.get().saturating_add(n);
        counter.set(next);
        next <= limit
    }
    pub fn check(&self) -> Result<(), PdfError> {
        for (used, limit, kind) in [
            (self.tokens.get(), self.limit(), LimitKind::PageTokens),
            (
                self.decoded.get(),
                self.config.max_text_decode_bytes(),
                LimitKind::TextDecodeBytes,
            ),
            (self.scanned.get(), self.scan_limit(), LimitKind::ScanBytes),
            (self.forms.get(), self.form_limit(), LimitKind::Forms),
            (self.lookahead.get(), self.inline_limit(), LimitKind::InlineBytes),
            (self.bytes.get(), 16 << 20, LimitKind::TextBytes),
        ] {
            if used > limit {
                return Err(PdfError::LimitExceeded { kind, limit });
            }
        }
        Ok(())
    }
}
