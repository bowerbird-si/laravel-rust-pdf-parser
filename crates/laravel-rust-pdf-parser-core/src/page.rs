//! PDF page handle providing text extraction, font/XObject lookup, content-stream commands,
//! positioned text matrices (`get_data_tm`), and bounding-box queries (`get_text_xy`).
//!
//! PHP equivalent: `Smalot\PdfParser\Page`.

use std::collections::{BTreeMap, HashSet};

use crate::content::{
    ContentCommand, ContentResolver, TextMatrixEntry, extract_configured_commands, extract_data_tm,
    extract_text_fragments, filter_text_commands,
};
use crate::document::Document;
use crate::element::{Element, Header, MetadataValue, ObjectId};
use crate::font::Font;
use crate::object::{ObjectKind, PdfObject};

/// A handle to a single PDF page inside a [`Document`].
///
/// PHP equivalent: `Smalot\PdfParser\Page`.
#[derive(Clone, Debug)]
pub struct Page<'doc> {
    doc: &'doc Document,
    id: ObjectId,
    page_number: usize,
    inherited_fonts: crate::document::PageFonts,
}

impl<'doc> Page<'doc> {
    pub(crate) fn new(
        doc: &'doc Document,
        id: ObjectId,
        page_number: usize,
        inherited_fonts: crate::document::PageFonts,
    ) -> Self {
        Self {
            doc,
            id,
            page_number,
            inherited_fonts,
        }
    }

    /// Returns this page's indirect object ID.
    #[must_use]
    pub const fn id(&self) -> ObjectId {
        self.id
    }

    /// Returns the 0-based page index in [`Document::get_pages`].
    ///
    /// PHP equivalent: `Page::getPageNumber()`.
    #[must_use]
    pub const fn page_number(&self) -> usize {
        self.page_number
    }

    /// Returns the page's underlying [`PdfObject`].
    #[must_use]
    pub fn object(&self) -> Option<&'doc PdfObject> {
        self.doc.get_object_by_id(self.id)
    }

    /// Returns the page's dictionary header.
    #[must_use]
    pub fn header(&self) -> &'doc Header {
        static EMPTY: std::sync::LazyLock<Header> = std::sync::LazyLock::new(Header::new);
        self.object().map_or(&EMPTY, PdfObject::header)
    }

    /// Returns the page's details map (`Type`, `MediaBox`, `Parent`, `Resources`, `Contents`, etc.).
    ///
    /// PHP equivalent: `Page::getDetails(bool $deep = true)`.
    #[must_use]
    pub fn get_details(&self, deep: bool) -> BTreeMap<String, MetadataValue> {
        self.doc.object_details(self.id, deep).unwrap_or_default()
    }

    /// Returns `true` if the parent document's `Producer` starts with `"FPDF"`.
    ///
    /// PHP equivalent: `Page::isFpdf()`.
    #[must_use]
    pub fn is_fpdf(&self) -> bool {
        self.doc.is_fpdf()
    }

    /// Wraps a named Form XObject referenced by this page as a read-only [`Page`] view for
    /// FPDF/FPDI documents that embed imported pages inside Form XObjects.
    ///
    /// Returns `None` if `xobject_name` does not resolve to a `/Subtype /Form` XObject.
    ///
    /// PHP equivalent: `Page::createPageForFpdf()` / `Page::getPDFObjectForFpdf()`.
    #[must_use]
    pub fn fpdf_xobject_page(&self, xobject_name: &str) -> Option<Page<'doc>> {
        let xobj = self.get_xobject(xobject_name).or_else(|| {
            let cleaned = clean_numeric_key(xobject_name);
            if cleaned.is_empty() {
                None
            } else {
                self.get_xobject(&cleaned)
            }
        })?;
        if *xobj.kind() != ObjectKind::FormXObject {
            return None;
        }
        Some(Page::new(
            self.doc,
            xobj.id(),
            self.page_number,
            self.effective_font_refs(),
        ))
    }

    /// Returns the page's fonts indexed by exact resource name and numeric-cleaned fallback key.
    ///
    /// Inherits fonts from ancestor `/Pages` nodes when the page defines none of its own.
    ///
    /// PHP equivalent: `Page::getFonts()`.
    #[must_use]
    pub fn get_fonts(&self) -> Vec<(String, &'doc Font)> {
        let pairs = self.effective_font_refs();
        resource_entries(&pairs, |id| self.doc.get_font_by_id(id))
    }

    /// Looks up a font on this page by exact resource name, falling back to the numeric-cleaned key.
    ///
    /// PHP equivalent: `Page::getFont(string $id)`.
    #[must_use]
    pub fn get_font(&self, id: &str) -> Option<&'doc Font> {
        self.shared_font(id).map(std::sync::Arc::as_ref)
    }
    fn shared_font(&self, id: &str) -> Option<&'doc std::sync::Arc<Font>> {
        let fonts = self.effective_font_refs();
        let key = fonts
            .lookup
            .get(id)
            .or_else(|| fonts.lookup.get(&clean_numeric_key(id)))?;
        self.doc.shared_font(*key)
    }
    /// Returns the page's XObjects indexed by exact resource name and numeric-cleaned fallback key.
    ///
    /// PHP equivalent: `Page::getXObjects()`.
    #[must_use]
    pub fn get_xobjects(&self) -> Vec<(String, &'doc PdfObject)> {
        let pairs = self.doc.resources(self.id, false);
        resource_entries(&pairs, |id| self.doc.get_object_by_id(id))
    }

    /// Looks up an XObject on this page by exact resource name.
    ///
    /// PHP equivalent: `Page::getXObject(string $id)`.
    #[must_use]
    pub fn get_xobject(&self, id: &str) -> Option<&'doc PdfObject> {
        let set = self.doc.resources(self.id, false);
        self.doc.get_object_by_id(*set.lookup.get(id)?)
    }

    /// Extracts text from an XObject referenced by this page (`Form` XObjects return their
    /// extracted text with trailing space; `Image` XObjects return `""`).
    ///
    /// PHP equivalent: `XObject\Form::getText(?Page $page)` / `XObject\Image::getText(?Page $page)`.
    pub fn get_xobject_text(&self, xobj: &PdfObject) -> Result<String, crate::PdfError> {
        if *xobj.kind() != ObjectKind::FormXObject {
            return Ok(String::new());
        }
        let mut visited = HashSet::new();
        visited.insert(self.id);
        visited.insert(xobj.id());
        let work = crate::budget::Extraction::new(self.doc.config());
        let text = self.extract_form_object_text(xobj, true, &mut visited, 1, &work);
        work.check()?;
        Ok(format!("{text} "))
    }

    /// Extracts all raw content-stream commands for this page.
    ///
    /// PHP equivalent: `Page::extractRawData()`.
    pub fn extract_raw_data(&self) -> Result<Vec<ContentCommand>, crate::PdfError> {
        let Some(stream) = self.resolve_contents() else {
            return Ok(Vec::new());
        };
        extract_configured_commands(&stream, self.doc.config())
    }

    /// Extracts font-decoded content-stream commands for this page.
    ///
    /// PHP equivalent: `Page::extractDecodedRawData()`.
    pub fn extract_decoded_raw_data(&self) -> Result<Vec<ContentCommand>, crate::PdfError> {
        self.extract_raw_data()
    }

    /// Returns filtered text-positioning, graphics-state, font, and text-showing commands.
    ///
    /// PHP equivalent: `Page::getDataCommands()`.
    pub fn get_data_commands(&self) -> Result<Vec<ContentCommand>, crate::PdfError> {
        Ok(filter_text_commands(&self.extract_raw_data()?))
    }

    /// Extracts plain text from this page with positional whitespace heuristics enabled.
    ///
    /// Returns the joined text followed by a single trailing space `" "` when `/Contents` is
    /// present, or `""` when `/Contents` is missing (matching PHP `Page::getText()`).
    ///
    /// PHP equivalent: `Page::getText(?Page $page = null)`.
    pub fn get_text(&self) -> Result<String, crate::PdfError> {
        let work = crate::budget::Extraction::new(self.doc.config());
        let text = self.text_counted(&work);
        work.check()?;
        Ok(text)
    }
    pub(crate) fn text_counted(&self, work: &crate::budget::Extraction) -> String {
        let Some(stream) = self.resolve_contents() else {
            return String::new();
        };
        let resolver = PageResolver {
            work,
            page: self,
            id: self.id,
            use_page_fallback_fonts: true,
            depth: 0,
        };
        let mut visited = HashSet::new();
        visited.insert(self.id);
        let fragments = extract_text_fragments(&stream, self.doc.config(), &resolver, true, &mut visited);
        let mut joined = fragments.concat();
        joined.push(' ');
        joined
    }

    /// Extracts decoded text fragments from this page without positional whitespace heuristics.
    ///
    /// PHP equivalent: `Page::getTextArray(?Page $page = null)`.
    pub fn get_text_array(&self) -> Result<Vec<String>, crate::PdfError> {
        let work = &crate::budget::Extraction::new(self.doc.config());
        let Some(stream) = self.resolve_contents() else {
            return Ok(Vec::new());
        };
        let resolver = PageResolver {
            work,
            page: self,
            id: self.id,
            use_page_fallback_fonts: true,
            depth: 0,
        };
        let mut visited = HashSet::new();
        visited.insert(self.id);
        let parts = extract_text_fragments(&stream, self.doc.config(), &resolver, false, &mut visited);
        work.check()?;
        Ok(parts)
    }

    /// Extracts positioned transformation matrix entries for each text-showing operator on the
    /// page.
    ///
    /// PHP equivalent: `Page::getDataTm(?array $dataCommands = null)`.
    pub fn get_data_tm(&self) -> Result<Vec<TextMatrixEntry>, crate::PdfError> {
        let work = &crate::budget::Extraction::new(self.doc.config());
        let result = self.positions(work);
        work.check()?;
        Ok(result)
    }
    fn positions(&self, work: &crate::budget::Extraction) -> Vec<TextMatrixEntry> {
        let Some(stream) = self.resolve_contents() else {
            return Vec::new();
        };
        let resolver = PageResolver {
            work,
            page: self,
            id: self.id,
            use_page_fallback_fonts: true,
            depth: 0,
        };
        extract_data_tm(&stream, self.doc.config(), &resolver)
    }

    /// Filters [`Self::get_data_tm`] entries whose `(x, y)` coordinates fall within the given
    /// tolerances. Returns an empty list if both `x` and `y` are `None`.
    ///
    /// PHP equivalent: `Page::getTextXY(?float $x, ?float $y, float $xError = 0, float $yError = 0)`.
    pub fn get_text_xy(
        &self,
        x: Option<f64>,
        y: Option<f64>,
        x_error: f64,
        y_error: f64,
    ) -> Result<Vec<TextMatrixEntry>, crate::PdfError> {
        if x.is_none() && y.is_none() {
            return Ok(Vec::new());
        }
        let xe = x_error.abs();
        let ye = y_error.abs();
        Ok(self
            .get_data_tm()?
            .into_iter()
            .filter(|entry| {
                let x_ok = x.is_none_or(|xv| (entry.matrix[4] - xv).abs() <= xe);
                let y_ok = y.is_none_or(|yv| (entry.matrix[5] - yv).abs() <= ye);
                x_ok && y_ok
            })
            .collect())
    }

    fn effective_font_refs(&self) -> crate::document::PageFonts {
        let own = self.doc.resources(self.id, true);
        if own.pairs.is_empty() {
            self.inherited_fonts.clone()
        } else {
            own
        }
    }

    // Account for every use of a stream, including indirect arrays, before concatenation.
    pub(crate) fn charge_contents(
        &self,
        remaining: &mut usize,
        work: &mut crate::budget::WorkBudget,
    ) -> Result<(), crate::PdfError> {
        let mut visits = 0;
        let mut pending = vec![self.id];
        while let Some(h) = pending.pop() {
            let set = self.doc.resources(h, false);
            if set.forms.is_empty() || !work.checked.insert(std::sync::Arc::as_ptr(&set).addr()) {
                continue;
            }
            for &id in &set.forms {
                if !work.seen.insert(id) {
                    continue;
                }
                if let Some(obj) = self.doc.get_object_by_id(id)
                    && *obj.kind() == ObjectKind::FormXObject
                {
                    crate::budget::charge(&mut visits, 1, 10000, crate::LimitKind::Forms)?;
                    crate::budget::charge(
                        &mut work.forms,
                        1,
                        self.doc.config().max_forms(),
                        crate::LimitKind::Forms,
                    )?;
                    let bytes = obj.content().unwrap_or_default();
                    *remaining =
                        remaining
                            .checked_sub(bytes.len())
                            .ok_or(crate::PdfError::LimitExceeded {
                                kind: crate::LimitKind::TotalDecodedBytes,
                                limit: self.doc.config().max_total_decoded_bytes(),
                            })?;

                    pending.push(obj.id());
                }
            }
        }
        let mut charge = |item: &crate::Element| {
            crate::budget::charge(
                &mut work.references,
                1,
                self.doc.config().max_content_references(),
                crate::LimitKind::ContentReferences,
            )?;
            let bytes = self
                .doc
                .resolve_object(item)
                .and_then(|o| o.content())
                .unwrap_or_default();

            let size = bytes.len();
            *remaining = remaining
                .checked_sub(size.max(1))
                .ok_or(crate::PdfError::LimitExceeded {
                    kind: crate::LimitKind::TotalDecodedBytes,
                    limit: self.doc.config().max_total_decoded_bytes(),
                })?;
            Ok::<_, crate::PdfError>(())
        };
        let contents = self.header().get("Contents");
        if let Element::Array(items) = contents {
            for item in items {
                charge(item)?;
            }
        } else if let Some(obj) = self.doc.resolve_object(contents) {
            if is_content_array(obj) {
                for (_, item) in obj.header().elements() {
                    charge(item)?;
                }
            } else {
                charge(contents)?;
            }
        }
        Ok(())
    }

    fn resolve_contents(&self) -> Option<Vec<u8>> {
        // Form XObject wrapped via `fpdf_xobject_page` stores its content stream directly on the
        // object rather than in `/Contents`.
        if let Some(obj) = self.object()
            && *obj.kind() == ObjectKind::FormXObject
        {
            return obj.content().map(<[u8]>::to_vec);
        }
        let contents_el = self.header().get("Contents");
        if contents_el.is_missing() || contents_el.is_null() {
            return None;
        }
        match contents_el {
            Element::Array(items) => {
                let mut combined = Vec::new();
                for (idx, item) in items.iter().enumerate() {
                    if let Some(obj) = self.doc.resolve_object(item)
                        && let Some(bytes) = obj.content()
                    {
                        if idx > 0 {
                            combined.push(b'\n');
                        }
                        combined.extend_from_slice(bytes);
                    }
                }
                Some(combined)
            }
            Element::XRef(_) => {
                let obj = self.doc.resolve_object(contents_el)?;
                // Indirect object wrapping an array of stream references.
                if is_content_array(obj) {
                    let mut combined = Vec::new();
                    for (_, item) in obj.header().elements() {
                        if let Some(sub) = self.doc.resolve_object(item)
                            && let Some(bytes) = sub.content()
                        {
                            combined.extend_from_slice(bytes);
                        }
                    }
                    return Some(combined);
                }
                Some(obj.content().unwrap_or(&[]).to_vec())
            }
            _ => None,
        }
    }

    fn extract_form_object_text(
        &self,
        xobj: &'doc PdfObject,
        positional: bool,
        visited: &mut HashSet<ObjectId>,
        depth: usize,
        work: &crate::budget::Extraction,
    ) -> String {
        let Some(stream) = xobj.content() else {
            return String::new();
        };
        let resolver = PageResolver {
            work,
            page: self,
            id: xobj.id(),
            use_page_fallback_fonts: true,
            depth,
        };
        let fragments = extract_text_fragments(stream, self.doc.config(), &resolver, positional, visited);
        fragments.concat()
    }
}

struct PageResolver<'a, 'doc> {
    work: &'a crate::budget::Extraction,
    page: &'a Page<'doc>,
    id: ObjectId,
    use_page_fallback_fonts: bool,
    depth: usize,
}

impl<'a, 'doc> ContentResolver for PageResolver<'a, 'doc> {
    fn work(&self) -> &crate::budget::Extraction {
        self.work
    }
    fn default_font(&self) -> std::sync::Arc<Font> {
        let own = self.page.doc.resources(self.id, true);
        if let Some((_, id)) = own.pairs.first()
            && let Some(font) = self.page.doc.shared_font(*id)
        {
            return font.clone();
        }
        if self.use_page_fallback_fonts
            && let Some((_, id)) = self.page.effective_font_refs().pairs.first()
            && let Some(font) = self.page.doc.shared_font(*id)
        {
            return font.clone();
        }
        self.page
            .doc
            .first_shared_font()
            .cloned()
            .unwrap_or_else(|| std::sync::Arc::new(Font::empty()))
    }

    fn font_by_name(&self, name: &str) -> Option<std::sync::Arc<Font>> {
        let own = self.page.doc.resources(self.id, true);
        if let Some(id) = own
            .lookup
            .get(name)
            .or_else(|| own.lookup.get(&clean_numeric_key(name)))
        {
            return self.page.doc.shared_font(*id).cloned();
        }
        if self.use_page_fallback_fonts {
            return self.page.shared_font(name).cloned();
        }
        None
    }

    fn all_fonts(&self) -> Vec<std::sync::Arc<Font>> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for id in self
            .page
            .doc
            .resources(self.id, true)
            .pairs
            .iter()
            .take(16)
            .map(|(_, id)| *id)
        {
            if seen.insert(id)
                && let Some(font) = self.page.doc.shared_font(id)
            {
                out.push(font.clone());
            }
        }
        if self.use_page_fallback_fonts {
            for id in self
                .page
                .effective_font_refs()
                .pairs
                .iter()
                .take(16)
                .map(|(_, id)| *id)
            {
                if seen.insert(id)
                    && let Some(font) = self.page.doc.shared_font(id)
                {
                    out.push(font.clone());
                }
            }
        }
        out
    }

    fn extract_form_xobject(
        &self,
        name: &str,
        positional: bool,
        visited: &mut HashSet<ObjectId>,
    ) -> Option<String> {
        let own = self.page.doc.resources(self.id, false);
        let fallback = self.page.doc.resources(self.page.id, false);
        let id = own.lookup.get(name).or_else(|| fallback.lookup.get(name))?;
        let obj = self.page.doc.get_object_by_id(*id)?;
        if *obj.kind() != ObjectKind::FormXObject {
            return None;
        }
        if self.depth >= self.page.doc.config().max_indirection_depth().min(64) || !visited.insert(obj.id()) {
            return None;
        }
        if !crate::budget::Extraction::add(&self.work.forms, 1, self.work.form_limit()) {
            return None;
        }
        let text = self
            .page
            .extract_form_object_text(obj, positional, visited, self.depth + 1, self.work);
        if text.is_empty() { None } else { Some(text) }
    }
}

fn is_content_array(obj: &PdfObject) -> bool {
    !obj.header().is_empty()
        && obj
            .header()
            .elements()
            .iter()
            .all(|(k, v)| k.bytes().all(|b| b.is_ascii_digit()) && v.as_xref().is_some())
}

pub(crate) fn clean_numeric_key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
        .collect()
}

fn resource_entries<T>(
    set: &crate::document::Resources,
    resolve: impl Fn(ObjectId) -> Option<T>,
) -> Vec<(String, T)> {
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    for (name, _) in &set.pairs {
        for key in [name.clone(), clean_numeric_key(name)] {
            if !key.is_empty()
                && seen.insert(key.clone())
                && let Some(item) = set.lookup.get(&key).and_then(|id| resolve(*id))
            {
                result.push((key, item));
            }
        }
    }
    result
}

#[test]
fn shared_font_selection() -> Result<(), crate::PdfError> {
    let mut doc = Document::new();
    let id = ObjectId::new(1, 0);
    doc.set_objects(vec![
        PdfObject::new(
            id,
            crate::Header::parse(b"<< /Type /Page /Resources << /Font << /F1 2 0 R >> >> >>", 32)?,
            None,
        ),
        PdfObject::new(
            ObjectId::new(2, 0),
            crate::Header::parse(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>", 32)?,
            None,
        ),
    ]);
    doc.init()?;
    let page = Page::new(&doc, id, 1, Default::default());
    let resolver = PageResolver {
        work: &crate::budget::Extraction::default(),
        page: &page,
        id,
        use_page_fallback_fonts: true,
        depth: 0,
    };
    let selected = resolver.font_by_name("F1");
    assert!(selected.is_some_and(|font| std::sync::Arc::ptr_eq(&font, &resolver.default_font())));
    Ok(())
}
