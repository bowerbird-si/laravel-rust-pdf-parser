//! PDF page handle providing text extraction, font/XObject lookup, content-stream commands,
//! positioned text matrices (`get_data_tm`), and bounding-box queries (`get_text_xy`).
//!
//! PHP equivalent: `Smalot\PdfParser\Page`.

use std::collections::{BTreeMap, HashSet};

use crate::content::{
    ContentCommand, ContentResolver, TextMatrixEntry, extract_data_tm, extract_raw_commands,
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
    inherited_fonts: std::sync::Arc<[(String, ObjectId)]>,
}

impl<'doc> Page<'doc> {
    pub(crate) fn new(
        doc: &'doc Document,
        id: ObjectId,
        page_number: usize,
        inherited_fonts: std::sync::Arc<[(String, ObjectId)]>,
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
            self.effective_font_refs().into(),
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
        let mut out: Vec<(String, &'doc Font)> = Vec::new();
        for (name, font_id) in pairs {
            if let Some(font) = self.doc.get_font_by_id(font_id) {
                insert_or_replace_pair(&mut out, name.clone(), font);
                let cleaned = clean_numeric_key(&name);
                if !cleaned.is_empty() && cleaned != name {
                    insert_or_replace_pair(&mut out, cleaned, font);
                }
            }
        }
        out
    }

    /// Looks up a font on this page by exact resource name, falling back to the numeric-cleaned key.
    ///
    /// PHP equivalent: `Page::getFont(string $id)`.
    #[must_use]
    pub fn get_font(&self, id: &str) -> Option<&'doc Font> {
        let fonts = self.get_fonts();
        if let Some((_, f)) = fonts.iter().find(|(k, _)| k == id) {
            return Some(*f);
        }
        let cleaned = clean_numeric_key(id);
        if !cleaned.is_empty()
            && let Some((_, f)) = fonts.iter().find(|(k, _)| k == &cleaned)
        {
            return Some(*f);
        }
        None
    }

    /// Returns the page's XObjects indexed by exact resource name and numeric-cleaned fallback key.
    ///
    /// PHP equivalent: `Page::getXObjects()`.
    #[must_use]
    pub fn get_xobjects(&self) -> Vec<(String, &'doc PdfObject)> {
        let pairs = self.doc.extract_resource_xobjects(self.header());
        let mut out: Vec<(String, &'doc PdfObject)> = Vec::new();
        for (name, obj_id) in pairs {
            if let Some(obj) = self.doc.get_object_by_id(obj_id) {
                insert_or_replace_pair(&mut out, name.clone(), obj);
                let cleaned = clean_numeric_key(&name);
                if !cleaned.is_empty() && cleaned != name {
                    insert_or_replace_pair(&mut out, cleaned, obj);
                }
            }
        }
        out
    }

    /// Looks up an XObject on this page by exact resource name.
    ///
    /// PHP equivalent: `Page::getXObject(string $id)`.
    #[must_use]
    pub fn get_xobject(&self, id: &str) -> Option<&'doc PdfObject> {
        self.get_xobjects()
            .into_iter()
            .find(|(k, _)| k == id)
            .map(|(_, obj)| obj)
    }

    /// Extracts text from an XObject referenced by this page (`Form` XObjects return their
    /// extracted text with trailing space; `Image` XObjects return `""`).
    ///
    /// PHP equivalent: `XObject\Form::getText(?Page $page)` / `XObject\Image::getText(?Page $page)`.
    #[must_use]
    pub fn get_xobject_text(&self, xobj: &PdfObject) -> String {
        if *xobj.kind() != ObjectKind::FormXObject {
            return String::new();
        }
        let mut visited = HashSet::new();
        visited.insert(self.id);
        visited.insert(xobj.id());
        let text = self.extract_form_object_text(xobj, true, &mut visited, 1);
        format!("{text} ")
    }

    /// Extracts all raw content-stream commands for this page.
    ///
    /// PHP equivalent: `Page::extractRawData()`.
    #[must_use]
    pub fn extract_raw_data(&self) -> Vec<ContentCommand> {
        let Some(stream) = self.resolve_contents() else {
            return Vec::new();
        };
        extract_raw_commands(&stream)
    }

    /// Extracts font-decoded content-stream commands for this page.
    ///
    /// PHP equivalent: `Page::extractDecodedRawData()`.
    #[must_use]
    pub fn extract_decoded_raw_data(&self) -> Vec<ContentCommand> {
        self.extract_raw_data()
    }

    /// Returns filtered text-positioning, graphics-state, font, and text-showing commands.
    ///
    /// PHP equivalent: `Page::getDataCommands()`.
    #[must_use]
    pub fn get_data_commands(&self) -> Vec<ContentCommand> {
        filter_text_commands(&self.extract_raw_data())
    }

    /// Extracts plain text from this page with positional whitespace heuristics enabled.
    ///
    /// Returns the joined text followed by a single trailing space `" "` when `/Contents` is
    /// present, or `""` when `/Contents` is missing (matching PHP `Page::getText()`).
    ///
    /// PHP equivalent: `Page::getText(?Page $page = null)`.
    #[must_use]
    pub fn get_text(&self) -> String {
        let Some(stream) = self.resolve_contents() else {
            return String::new();
        };
        let resolver = PageResolver {
            page: self,
            header: self.header(),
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
    #[must_use]
    pub fn get_text_array(&self) -> Vec<String> {
        let Some(stream) = self.resolve_contents() else {
            return Vec::new();
        };
        let resolver = PageResolver {
            page: self,
            header: self.header(),
            use_page_fallback_fonts: true,
            depth: 0,
        };
        let mut visited = HashSet::new();
        visited.insert(self.id);
        extract_text_fragments(&stream, self.doc.config(), &resolver, false, &mut visited)
    }

    /// Extracts positioned transformation matrix entries for each text-showing operator on the
    /// page.
    ///
    /// PHP equivalent: `Page::getDataTm(?array $dataCommands = null)`.
    #[must_use]
    pub fn get_data_tm(&self) -> Vec<TextMatrixEntry> {
        let Some(stream) = self.resolve_contents() else {
            return Vec::new();
        };
        let resolver = PageResolver {
            page: self,
            header: self.header(),
            use_page_fallback_fonts: true,
            depth: 0,
        };
        extract_data_tm(&stream, self.doc.config(), &resolver)
    }

    /// Filters [`Self::get_data_tm`] entries whose `(x, y)` coordinates fall within the given
    /// tolerances. Returns an empty list if both `x` and `y` are `None`.
    ///
    /// PHP equivalent: `Page::getTextXY(?float $x, ?float $y, float $xError = 0, float $yError = 0)`.
    #[must_use]
    pub fn get_text_xy(
        &self,
        x: Option<f64>,
        y: Option<f64>,
        x_error: f64,
        y_error: f64,
    ) -> Vec<TextMatrixEntry> {
        if x.is_none() && y.is_none() {
            return Vec::new();
        }
        let xe = x_error.abs();
        let ye = y_error.abs();
        self.get_data_tm()
            .into_iter()
            .filter(|entry| {
                let x_ok = x.is_none_or(|xv| (entry.matrix[4] - xv).abs() <= xe);
                let y_ok = y.is_none_or(|yv| (entry.matrix[5] - yv).abs() <= ye);
                x_ok && y_ok
            })
            .collect()
    }

    fn effective_font_refs(&self) -> Vec<(String, ObjectId)> {
        let own = self.doc.extract_resource_fonts(self.header());
        if own.is_empty() {
            self.inherited_fonts.to_vec()
        } else {
            own
        }
    }

    // Account for every use of a stream, including indirect arrays, before concatenation.
    pub(crate) fn charge_contents(&self, remaining: &mut usize) -> Result<(), crate::PdfError> {
        let mut charge = |item: &crate::Element| {
            let size = self
                .doc
                .resolve_object(item)
                .and_then(|o| o.content())
                .map_or(0, <[u8]>::len);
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
            if obj.header().elements().first().is_some_and(|(key, _)| key == "0") {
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
                if !obj.header().is_empty()
                    && obj
                        .header()
                        .elements()
                        .iter()
                        .all(|(k, v)| k.bytes().all(|b| b.is_ascii_digit()) && v.as_xref().is_some())
                {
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
    ) -> String {
        let Some(stream) = xobj.content() else {
            return String::new();
        };
        let resolver = PageResolver {
            page: self,
            header: xobj.header(),
            use_page_fallback_fonts: true,
            depth,
        };
        let fragments = extract_text_fragments(stream, self.doc.config(), &resolver, positional, visited);
        fragments.concat()
    }
}

struct PageResolver<'a, 'doc> {
    page: &'a Page<'doc>,
    header: &'doc Header,
    use_page_fallback_fonts: bool,
    depth: usize,
}

impl<'a, 'doc> ContentResolver for PageResolver<'a, 'doc> {
    fn default_font(&self) -> Font {
        let own = self.page.doc.extract_resource_fonts(self.header);
        if let Some((_, id)) = own.first()
            && let Some(font) = self.page.doc.get_font_by_id(*id)
        {
            return font.clone();
        }
        if self.use_page_fallback_fonts
            && let Some((_, font)) = self.page.get_fonts().first()
        {
            return (*font).clone();
        }
        self.page
            .doc
            .get_first_font()
            .cloned()
            .unwrap_or_else(Font::empty)
    }

    fn font_by_name(&self, name: &str) -> Option<Font> {
        let own = self.page.doc.extract_resource_fonts(self.header);
        if let Some((_, id)) = own.iter().find(|(k, _)| k == name)
            && let Some(font) = self.page.doc.get_font_by_id(*id)
        {
            return Some(font.clone());
        }
        let cleaned = clean_numeric_key(name);
        if !cleaned.is_empty()
            && let Some((_, id)) = own.iter().find(|(k, _)| clean_numeric_key(k) == cleaned)
            && let Some(font) = self.page.doc.get_font_by_id(*id)
        {
            return Some(font.clone());
        }
        if self.use_page_fallback_fonts {
            return self.page.get_font(name).cloned();
        }
        None
    }

    fn all_fonts(&self) -> Vec<Font> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for (_, id) in self.page.doc.extract_resource_fonts(self.header) {
            if seen.insert(id)
                && let Some(font) = self.page.doc.get_font_by_id(id)
            {
                out.push(font.clone());
            }
        }
        if self.use_page_fallback_fonts {
            for (_, id) in self.page.effective_font_refs() {
                if seen.insert(id)
                    && let Some(font) = self.page.doc.get_font_by_id(id)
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
        let own_xobjs = self.page.doc.extract_resource_xobjects(self.header);
        let obj = own_xobjs
            .iter()
            .find(|(k, _)| k == name)
            .and_then(|(_, id)| self.page.doc.get_object_by_id(*id))
            .or_else(|| self.page.get_xobject(name))?;

        if *obj.kind() != ObjectKind::FormXObject {
            return None;
        }
        if self.depth >= self.page.doc.config().max_indirection_depth().min(64) || !visited.insert(obj.id()) {
            return None;
        }
        let text = self
            .page
            .extract_form_object_text(obj, positional, visited, self.depth + 1);
        if text.is_empty() { None } else { Some(text) }
    }
}

fn clean_numeric_key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
        .collect()
}

fn insert_or_replace_pair<T>(vec: &mut Vec<(String, T)>, key: String, val: T) {
    if let Some(existing) = vec.iter_mut().find(|(k, _)| k == &key) {
        existing.1 = val;
    } else {
        vec.push((key, val));
    }
}
