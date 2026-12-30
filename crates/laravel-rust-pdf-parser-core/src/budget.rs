use crate::{LimitKind, PdfError};
#[derive(Clone, Debug, Default)]
pub(crate) struct WorkBudget {
    pub checked: std::collections::HashSet<usize>,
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
    page_limit: Option<usize>,
    pub scanned: Cell<usize>,
    pub forms: Cell<usize>,
    pub bytes: Cell<usize>,
    pub lookahead: Cell<usize>,
}
impl Extraction {
    pub fn new(cfg: &crate::Config) -> Self {
        Self {
            page_limit: Some(cfg.max_page_tokens()),
            ..Self::default()
        }
    }
    pub fn limit(&self) -> usize {
        self.page_limit.unwrap_or(1_000_000)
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
            (self.tokens.get(), self.limit(), LimitKind::Values),
            (self.scanned.get(), 256 << 20, LimitKind::Values),
            (self.forms.get(), 100_000, LimitKind::Forms),
            (self.lookahead.get(), 32 << 20, LimitKind::Values),
            (self.bytes.get(), 16 << 20, LimitKind::TextBytes),
        ] {
            if used > limit {
                return Err(PdfError::LimitExceeded { kind, limit });
            }
        }
        Ok(())
    }
}
