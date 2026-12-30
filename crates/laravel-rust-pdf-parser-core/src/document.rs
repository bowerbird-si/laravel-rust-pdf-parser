//! Parsed PDF document container, type/subtype index, font initialization, page tree traversal,
//! and metadata aggregation.
//!
//! PHP equivalent: `Smalot\PdfParser\Document` and `Smalot\PdfParser\Pages`.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::cmap::ToUnicodeCMap;
use std::sync::Arc;
#[derive(Clone, Debug, Default)]
pub(crate) struct Resources {
    pub forms: Vec<ObjectId>,
    pub pairs: Vec<(String, ObjectId)>,
    pub lookup: HashMap<String, ObjectId>,
}
pub(crate) type PageFonts = Arc<Resources>;
type PageList = Vec<(ObjectId, PageFonts)>;
use crate::config::Config;
use crate::element::{Element, Header, MetadataValue, ObjectId};
use crate::encoding::Encoding;
use crate::error::PdfError;
use crate::font::Font;
use crate::object::{ObjectKind, PdfObject};
use crate::page::Page;
use crate::xmp;

/// Two-level object index for a single PDF `/Type` entry in [`Document::get_dictionary`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypeIndex {
    /// All indirect object IDs with this `/Type`, in insertion order.
    pub all: Vec<ObjectId>,
    /// Indirect object IDs grouped by `/Subtype`.
    pub subtypes: BTreeMap<String, Vec<ObjectId>>,
}

/// A parsed PDF document owning all indirect objects, resolved fonts, trailer metadata, and XMP
/// properties.
///
/// `Document` is `Send + Sync` and holds no global mutable state.
///
/// PHP equivalent: `Smalot\PdfParser\Document`.
#[derive(Clone, Debug)]
pub struct Document {
    cached_pages: std::sync::OnceLock<PageList>,
    pub(crate) page_count: Option<usize>,
    config: Config,
    trailer: Header,
    objects: Vec<PdfObject>,
    object_index: HashMap<ObjectId, usize>,
    dictionary: BTreeMap<String, TypeIndex>,
    fonts: HashMap<ObjectId, Arc<Font>>,
    resources: HashMap<(ObjectId, bool), PageFonts>,
    font_order: Vec<ObjectId>,
    encodings: HashMap<ObjectId, Arc<Encoding>>,
    differences: HashMap<ObjectId, crate::encoding::Differences>,
    xmp_nodes: usize,
    xmp_metadata: BTreeMap<String, MetadataValue>,
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    /// Creates an empty document with default [`Config`].
    ///
    /// PHP equivalent: `new Document()`.
    #[must_use]
    pub fn new() -> Self {
        Self::with_config(Config::default())
    }

    /// Creates an empty document with the supplied [`Config`].
    #[must_use]
    pub fn with_config(config: Config) -> Self {
        Self {
            config,
            cached_pages: Default::default(),
            page_count: None,
            trailer: Header::new(),
            objects: Vec::new(),
            object_index: HashMap::new(),
            dictionary: BTreeMap::new(),
            fonts: HashMap::new(),
            resources: HashMap::new(),
            font_order: Vec::new(),
            encodings: HashMap::new(),
            differences: HashMap::new(),
            xmp_nodes: 0,
            xmp_metadata: BTreeMap::new(),
        }
    }

    /// Returns this document's configuration.
    #[must_use]
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Sets the document's trailer dictionary header.
    ///
    /// PHP equivalent: `Document::setTrailer(Header $trailer)`.
    pub fn set_trailer(&mut self, trailer: Header) {
        self.cached_pages.take();
        self.page_count = None;
        self.trailer = trailer;
    }

    /// Replaces the document's indirect objects. Call [`Self::init`] afterwards to rebuild the
    /// type/subtype index, fonts, encodings, and XMP metadata.
    ///
    /// PHP equivalent: `Document::setObjects(array $objects)`.
    pub fn set_objects(&mut self, objects: Vec<PdfObject>) {
        self.object_index.clear();
        self.cached_pages.take();
        self.page_count = None;
        self.objects = objects;
        for (idx, obj) in self.objects.iter().enumerate() {
            self.object_index.insert(obj.id(), idx);
        }
    }

    /// Parses an XMP XML packet and merges its properties into the document's XMP metadata map
    /// (if `dc:format` is absent or `"application/pdf"`).
    ///
    /// PHP equivalent: `Document::extractXMPMetadata(string $content)`.
    pub fn extract_xmp_metadata(&mut self, xml: &[u8]) -> Result<(), PdfError> {
        let extracted = xmp::read_packet(xml, &self.config, &mut self.xmp_nodes)?;
        for (k, v) in extracted {
            self.xmp_metadata.insert(k, v);
        }
        Ok(())
    }

    /// Builds the type/subtype dictionary index, initializes encoding objects, resolves fonts and
    /// `ToUnicode` CMaps, and extracts XMP metadata streams.
    ///
    /// PHP equivalent: `Document::init()`.
    pub fn init(&mut self) -> Result<(), PdfError> {
        self.cached_pages.take();
        self.xmp_nodes = 0;
        self.dictionary.clear();
        self.encodings.clear();
        self.fonts.clear();
        let mut resources = HashMap::new();
        let mut sets = HashMap::new();
        let mut inline = Vec::new();
        let mut count = self
            .objects
            .iter()
            .filter(|o| o.header().get("Type").as_name() == Some("Font"))
            .count();
        let limit = self.config.max_fonts();
        let check_fonts = |n| {
            if n > limit {
                Err(PdfError::LimitExceeded {
                    kind: crate::LimitKind::Fonts,
                    limit,
                })
            } else {
                Ok(())
            }
        };
        check_fonts(count)?;
        let mut next = u32::MAX;
        for obj in &self.objects {
            let h = obj.header();
            let res = match h.get("Resources") {
                Element::Dict(d) => d,
                el => {
                    let Some(o) = self.resolve_object(el) else {
                        continue;
                    };
                    o.header()
                }
            };
            for (key, font) in [("Font", true), ("XObject", false)] {
                let sub = match res.get(key) {
                    Element::Dict(d) => d,
                    el => {
                        let Some(o) = self.resolve_object(el) else {
                            continue;
                        };
                        o.header()
                    }
                };
                let set = sets.entry(std::ptr::from_ref(sub)).or_insert_with(|| {
                    let mut set = Resources::default();
                    let mut unique = HashSet::new();
                    for (name, v) in sub.elements() {
                        let id = match v {
                            Element::Dict(h) if font => {
                                count += 1;
                                if count > limit {
                                    return Arc::new(set);
                                }
                                // Inline fonts have no indirect IDs. Keep their handles out of the object index.
                                while self.object_index.contains_key(&ObjectId::new(next, u16::MAX)) {
                                    next = next.saturating_sub(1);
                                }
                                let handle = ObjectId::new(next, u16::MAX);
                                next = next.saturating_sub(1);
                                inline.push((handle, h.clone()));
                                Some(handle)
                            }
                            _ => v.as_xref(),
                        };
                        if let Some(id) = id {
                            if !font
                                && unique.insert(id)
                                && self
                                    .get_object_by_id(id)
                                    .is_some_and(|o| *o.kind() == ObjectKind::FormXObject)
                            {
                                set.forms.push(id);
                            }
                            set.pairs.push((name.clone(), id));
                            let alias = crate::page::clean_numeric_key(name);
                            if !alias.is_empty() {
                                set.lookup.insert(alias, id);
                            }
                        }
                    }
                    set.lookup.extend(set.pairs.iter().cloned());
                    Arc::new(set)
                });
                check_fonts(count)?;
                resources.insert((obj.id(), font), Arc::clone(set));
            }
        }
        self.resources = resources;
        self.font_order.clear();

        // 1. Build type/subtype index and collect Metadata/Encoding/Font object IDs.
        let mut encoding_ids = Vec::new();
        let mut font_ids = Vec::new();
        let mut metadata_streams: Vec<Vec<u8>> = Vec::new();

        for obj in &self.objects {
            let obj_type = obj.header().get("Type").as_name().unwrap_or("");
            let subtype = obj.header().get("Subtype").as_name().unwrap_or("");

            if !obj_type.is_empty() {
                let entry = self.dictionary.entry(obj_type.to_owned()).or_default();
                entry.all.push(obj.id());
                if !subtype.is_empty() {
                    entry
                        .subtypes
                        .entry(subtype.to_owned())
                        .or_default()
                        .push(obj.id());
                }
            }

            if obj_type == "Encoding" {
                encoding_ids.push(obj.id());
            } else if obj_type == "Font" {
                font_ids.push(obj.id());
            } else if obj_type == "Metadata"
                && let Some(bytes) = obj.content()
                && !bytes.is_empty()
            {
                metadata_streams.push(bytes.to_vec());
            }
        }

        // 2. Initialize standalone Encoding objects (ignore errors on malformed unrelated objects).
        encoding_ids.extend(
            self.objects
                .iter()
                .filter_map(|obj| obj.header().get("Encoding").as_xref()),
        );
        encoding_ids.extend(inline.iter().filter_map(|(_, h)| h.get("Encoding").as_xref()));
        encoding_ids.sort_unstable();
        encoding_ids.dedup();
        self.differences.clear();
        for header in self
            .objects
            .iter()
            .map(crate::PdfObject::header)
            .chain(inline.iter().map(|(_, h)| h))
        {
            for h in [Some(header), header.get("Encoding").as_dict()]
                .into_iter()
                .flatten()
            {
                if let Some(obj) = self.resolve_object(h.get("Differences"))
                    && !self.differences.contains_key(&obj.id())
                {
                    let id = obj.id();
                    let items = Encoding::differences(obj.header().elements().iter().map(|(_, el)| el));
                    self.differences.insert(id, items);
                }
            }
        }
        for id in encoding_ids {
            if let Some(obj) = self.get_object_by_id(id)
                && let Ok(enc) = self.encoding_from_header(obj.header())
            {
                self.encodings.insert(id, Arc::new(enc.indirect()));
            }
        }

        // 3. Extract XMP metadata packets in encounter order.
        for stream in metadata_streams {
            self.extract_xmp_metadata(&stream)?;
        }

        // 4. Initialize Font objects (ToUnicode CMap, Encoding, Widths, DescendantFonts).
        let mut maps = HashMap::new();
        let mut widths_cache = HashMap::new();
        let mut left = self.config.max_cmap_entries();
        let mut targets = 0;
        for id in font_ids {
            let Some(obj) = self.get_object_by_id(id) else {
                continue;
            };
            let font = self.build_font(
                obj.header(),
                &mut maps,
                &mut widths_cache,
                &mut left,
                &mut targets,
            )?;
            self.font_order.push(id);
            self.fonts.insert(id, Arc::new(font));
        }
        for (id, h) in inline {
            let font = self.build_font(&h, &mut maps, &mut widths_cache, &mut left, &mut targets)?;
            self.fonts.insert(id, Arc::new(font));
        }

        Ok(())
    }

    fn build_font(
        &self,
        header: &Header,
        maps: &mut HashMap<ObjectId, Arc<ToUnicodeCMap>>,
        widths_cache: &mut HashMap<ObjectId, Arc<[f64]>>,
        left: &mut usize,
        targets: &mut usize,
    ) -> Result<Font, PdfError> {
        // Resolve /Encoding (direct Name, direct Dict, or indirect Encoding/Dict object).
        let (encoding_name, encoding_obj) = self.resolve_font_encoding(header.get("Encoding"));

        // Resolve /ToUnicode stream.
        let cmap = if let Some(to_unicode_obj) = self.resolve_object(header.get("ToUnicode"))
            && let Some(bytes) = to_unicode_obj.content()
            && !bytes.is_empty()
        {
            if let Some(cached) = maps.get(&to_unicode_obj.id()) {
                Some(Arc::clone(cached))
            } else {
                let (map, count) = ToUnicodeCMap::parse_counted(bytes, &self.config)?;
                crate::budget::charge(
                    targets,
                    map.table.values().map(String::len).sum(),
                    16 * 1024 * 1024,
                    crate::LimitKind::TextBytes,
                )?;
                let map = Arc::new(map);
                *left = left.checked_sub(count).ok_or(PdfError::LimitExceeded {
                    kind: crate::LimitKind::CmapEntries,
                    limit: self.config.max_cmap_entries(),
                })?;
                maps.insert(to_unicode_obj.id(), Arc::clone(&map));
                Some(map)
            }
        } else {
            None
        };

        // Resolve /Widths (direct array or indirect object wrapping an array).
        let el = header.get("Widths");
        let widths = if let Some(v) = el.as_xref().and_then(|id| widths_cache.get(&id)) {
            Arc::clone(v)
        } else {
            let widths: Arc<[f64]> = self.resolve_font_widths(el).into();
            *left = left.checked_sub(widths.len()).ok_or(PdfError::LimitExceeded {
                kind: crate::LimitKind::CmapEntries,
                limit: self.config.max_cmap_entries(),
            })?;
            if let Some(id) = el.as_xref() {
                widths_cache.insert(id, widths.clone());
            }
            widths
        };

        // Detect /DescendantFonts presence (with cycle guard).
        let has_descendant_fonts = self.has_descendant_fonts(header.get("DescendantFonts"));

        Ok(Font::from_parts(
            header.clone(),
            encoding_name,
            encoding_obj,
            cmap,
            has_descendant_fonts,
            widths,
        ))
    }

    fn encoding_from_header(&self, h: &Header) -> Result<Encoding, PdfError> {
        if let Some(items) = h
            .get("Differences")
            .as_xref()
            .and_then(|id| self.differences.get(&id))
        {
            Encoding::with_differences(h, Some(items.clone()))
        } else {
            Encoding::from_header(h)
        }
    }
    fn resolve_font_encoding(&self, el: &Element) -> (Option<String>, Option<Arc<Encoding>>) {
        match el {
            Element::Name(name) => (Some(name.clone()), None),
            Element::Dict(dict) => match self.encoding_from_header(dict) {
                Ok(enc) => (Some(enc.base_encoding().to_owned()), Some(Arc::new(enc))),
                Err(_) => (dict.get("BaseEncoding").as_name().map(str::to_owned), None),
            },
            Element::XRef(ref_id) => {
                if let Some(enc) = self.encodings.get(ref_id) {
                    return (Some(enc.base_encoding().to_owned()), Some(enc.clone()));
                }
                if let Some(target) = self.resolve_object(el) {
                    (
                        target.header().get("BaseEncoding").as_name().map(str::to_owned),
                        None,
                    )
                } else {
                    (None, None)
                }
            }
            _ => (None, None),
        }
    }

    fn resolve_font_widths(&self, el: &Element) -> Vec<f64> {
        let mut out = Vec::new();
        match el {
            Element::Array(items) => {
                for item in items {
                    if let Some(n) = item.as_f64() {
                        out.push(n);
                    }
                }
            }
            Element::XRef(_) => {
                if let Some(target) = self.resolve_object(el) {
                    for (_, item) in target.header().elements() {
                        if let Some(n) = item.as_f64() {
                            out.push(n);
                        }
                    }
                }
            }
            _ => {}
        }
        out
    }

    fn has_descendant_fonts(&self, el: &Element) -> bool {
        match el {
            Element::Array(items) => !items.is_empty(),
            Element::XRef(id) => {
                let mut visited = HashSet::new();
                visited.insert(*id);
                self.get_object_by_id(*id).is_some()
            }
            _ => false,
        }
    }

    /// Resolves an indirect [`Element::XRef`] to a [`PdfObject`], guarding against cycles and
    /// excessive indirection depth.
    #[must_use]
    pub fn resolve_object(&self, el: &Element) -> Option<&PdfObject> {
        let Element::XRef(current_id) = *el else {
            return None;
        };
        let mut visited = HashSet::new();
        if self.config.max_indirection_depth() == 0 || !visited.insert(current_id) {
            return None;
        }
        self.get_object_by_id(current_id)
    }

    /// Returns all parsed indirect objects in insertion order.
    ///
    /// PHP equivalent: `Document::getObjects()`.
    #[must_use]
    pub fn get_objects(&self) -> &[PdfObject] {
        &self.objects
    }

    /// Looks up an indirect object by [`ObjectId`].
    ///
    /// PHP equivalent: `Document::getObjectById(string $id)`.
    #[must_use]
    pub fn get_object_by_id(&self, id: ObjectId) -> Option<&PdfObject> {
        self.object_index.get(&id).and_then(|&idx| self.objects.get(idx))
    }

    /// Looks up an indirect object by `"<obj>_<gen>"` string ID.
    ///
    /// PHP equivalent: `Document::getObjectById(string $id)`.
    #[must_use]
    pub fn get_object_by_id_str(&self, id: &str) -> Option<&PdfObject> {
        let parsed = id.parse::<ObjectId>().ok()?;
        self.get_object_by_id(parsed)
    }

    /// Returns all objects matching `/Type` and optional `/Subtype`, preserving insertion order.
    ///
    /// PHP equivalent: `Document::getObjectsByType(string $type, ?string $subtype = null)`.
    #[must_use]
    pub fn get_objects_by_type(&self, obj_type: &str, subtype: Option<&str>) -> Vec<&PdfObject> {
        let Some(entry) = self.dictionary.get(obj_type) else {
            return Vec::new();
        };
        let ids: &[ObjectId] = match subtype {
            Some(st) if !st.is_empty() => entry.subtypes.get(st).map_or(&[], Vec::as_slice),
            _ => &entry.all,
        };
        ids.iter().filter_map(|&id| self.get_object_by_id(id)).collect()
    }

    /// Returns `true` if any object matches `/Type` and optional `/Subtype`.
    ///
    /// PHP equivalent: `Document::hasObjectsByType(string $type, ?string $subtype = null)`.
    #[must_use]
    pub fn has_objects_by_type(&self, obj_type: &str, subtype: Option<&str>) -> bool {
        !self.get_objects_by_type(obj_type, subtype).is_empty()
    }

    /// Returns the two-level `/Type` -> `/Subtype` index.
    ///
    /// PHP equivalent: `Document::getDictionary()`.
    #[must_use]
    pub fn get_dictionary(&self) -> &BTreeMap<String, TypeIndex> {
        &self.dictionary
    }

    /// Returns all parsed fonts keyed by object ID in insertion order.
    ///
    /// PHP equivalent: `Document::getFonts()`.
    #[must_use]
    pub fn get_fonts(&self) -> Vec<(ObjectId, &Font)> {
        self.font_order
            .iter()
            .filter_map(|&id| self.fonts.get(&id).map(|f| (id, f.as_ref())))
            .collect()
    }

    /// Returns the first font in the document, or `None` if the document has no fonts.
    ///
    /// PHP equivalent: `Document::getFirstFont()`.
    #[must_use]
    pub fn get_first_font(&self) -> Option<&Font> {
        self.first_shared_font().map(Arc::as_ref)
    }
    pub(crate) fn first_shared_font(&self) -> Option<&Arc<Font>> {
        self.font_order.first().and_then(|id| self.fonts.get(id))
    }

    /// Looks up a parsed font by its indirect object ID.
    #[must_use]
    pub fn get_font_by_id(&self, id: ObjectId) -> Option<&Font> {
        self.shared_font(id).map(Arc::as_ref)
    }
    pub(crate) fn shared_font(&self, id: ObjectId) -> Option<&Arc<Font>> {
        self.fonts.get(&id)
    }

    /// Looks up a parsed encoding object by its indirect object ID.
    #[must_use]
    pub fn get_encoding_by_id(&self, id: ObjectId) -> Option<&Encoding> {
        self.encodings.get(&id).map(Arc::as_ref)
    }

    /// Returns the parsed trailer dictionary header.
    ///
    /// PHP equivalent: `Document::getTrailer()`.
    #[must_use]
    pub fn get_trailer(&self) -> &Header {
        &self.trailer
    }

    /// Returns the details map for an indirect object, using specialized `Font`/`Encoding` details
    /// where applicable and resolving indirect references with `deep = false` to prevent cycles.
    ///
    /// PHP equivalent: `PDFObject::getDetails(bool $deep = true)`.
    #[must_use]
    pub fn object_details(&self, id: ObjectId, deep: bool) -> Option<BTreeMap<String, MetadataValue>> {
        let obj = self.get_object_by_id(id)?;
        match obj.kind() {
            ObjectKind::Font(_) => self.fonts.get(&id).map(|f| f.details(deep)),
            ObjectKind::Encoding => self.encodings.get(&id).map(|e| e.details()),
            _ => Some(
                obj.header()
                    .details_with_resolver(&|ref_id| self.object_details(ref_id, false), deep),
            ),
        }
    }

    /// Returns ordered [`Page`] handles for this document following PHP's four-step resolution
    /// priority (Catalog -> `/Pages` -> `/Page` -> [`PdfError::MissingCatalog`]) with cycle
    /// protection and `/Resources /Font` inheritance.
    ///
    /// PHP equivalent: `Document::getPages()`.
    pub fn get_pages(&self) -> Result<Vec<Page<'_>>, PdfError> {
        if let Some(items) = self.cached_pages.get() {
            return Ok(self.wrap_pages(items.clone()));
        }
        let mut collected: PageList = Vec::new();
        let mut visited_nodes = HashSet::new();

        // A trailer reference is authoritative, even if its target was removed.
        if self.trailer.get("Root").as_xref().is_some()
            && self.resolve_object(self.trailer.get("Root")).is_none()
        {
            return Err(PdfError::MissingCatalog);
        }
        if let Some(catalog) = self
            .resolve_object(self.trailer.get("Root"))
            .or_else(|| self.get_objects_by_type("Catalog", None).into_iter().next())
        {
            if let Some(pages_id) = catalog.header().get("Pages").as_xref() {
                self.collect_pages(pages_id, true, &mut visited_nodes, &mut collected)?;
            }
            if !collected.is_empty() || catalog.header().get("Pages").as_xref().is_some() {
                return self.checked_pages(collected, true);
            }
        }

        // Priority 2: all `/Type /Pages` objects.
        let pages_objs = self.get_objects_by_type("Pages", None);
        if !pages_objs.is_empty() {
            for p_obj in pages_objs {
                self.collect_pages(p_obj.id(), true, &mut visited_nodes, &mut collected)?;
            }
            return self.checked_pages(collected, true);
        }

        // Priority 3: all `/Type /Page` objects in object-map order.
        let page_objs = self.get_objects_by_type("Page", None);
        if !page_objs.is_empty() {
            for p_obj in page_objs
                .into_iter()
                .take(self.config.max_pages().saturating_add(1))
            {
                collected.push((p_obj.id(), Arc::default()));
            }
            return self.checked_pages(collected, true);
        }

        // Priority 4: missing catalog error.
        Err(PdfError::MissingCatalog)
    }

    /// Returns the immediate child page IDs of a `/Type /Pages` node (`deep = false`) or all
    /// descendant pages (`deep = true`).
    ///
    /// PHP equivalent: `Pages::getPages(bool $deep = false)`.
    pub fn get_pages_from_node(&self, pages_id: ObjectId, deep: bool) -> Result<Vec<Page<'_>>, PdfError> {
        let mut collected = Vec::new();
        let mut visited_nodes = HashSet::new();
        self.collect_pages(pages_id, deep, &mut visited_nodes, &mut collected)?;
        self.checked_pages(collected, false)
    }

    fn collect_pages(
        &self,
        root: ObjectId,
        deep: bool,
        visited: &mut HashSet<ObjectId>,
        out: &mut PageList,
    ) -> Result<(), PdfError> {
        let mut pending = vec![(root, 0usize, PageFonts::default())];
        while let Some((id, depth, inherited)) = pending.pop() {
            if out.len() > self.config.max_pages() {
                break;
            }
            let Some(obj) = self.get_object_by_id(id) else {
                continue;
            };
            if obj.header().get("Type").as_name() == Some("Page") {
                out.push((id, inherited));
                continue;
            }
            if depth > self.config.max_page_tree_depth() {
                return Err(PdfError::LimitExceeded {
                    kind: crate::LimitKind::PageTreeDepth,
                    limit: self.config.max_page_tree_depth(),
                });
            }
            if (!deep && depth != 0) || !visited.insert(id) {
                continue;
            }
            let own = self.resources(obj.id(), true);
            let fonts = if own.pairs.is_empty() { inherited } else { own };
            for child in self
                .resolve_kids_array(obj.header().get("Kids"))
                .into_iter()
                .rev()
            {
                pending.push((child, depth + 1, Arc::clone(&fonts)));
            }
        }
        Ok(())
    }

    fn resolve_kids_array(&self, el: &Element) -> Vec<ObjectId> {
        let mut out = Vec::new();
        match el {
            Element::Array(items) => {
                for item in items {
                    if let Some(id) = item.as_xref() {
                        out.push(id);
                    }
                }
            }
            Element::XRef(_) => {
                if let Some(obj) = self.resolve_object(el) {
                    for (_, item) in obj.header().elements() {
                        if let Some(id) = item.as_xref() {
                            out.push(id);
                        }
                    }
                }
            }
            _ => {}
        }
        out
    }

    pub(crate) fn resources(&self, id: ObjectId, font: bool) -> PageFonts {
        self.resources.get(&(id, font)).cloned().unwrap_or_default()
    }
    fn checked_pages(&self, items: PageList, cache: bool) -> Result<Vec<Page<'_>>, PdfError> {
        if items.len() > self.config.max_pages() {
            return Err(PdfError::LimitExceeded {
                kind: crate::LimitKind::Pages,
                limit: self.config.max_pages(),
            });
        }
        let pages = self.wrap_pages(items.clone());
        let limit = self.config.max_total_decoded_bytes();
        {
            let mut work = crate::budget::WorkBudget::default();
            for page in &pages {
                let mut remaining = if limit == 0 { usize::MAX } else { limit };
                page.charge_contents(&mut remaining, &mut work)?;
            }
        }
        if cache {
            let _ = self.cached_pages.set(items);
        }
        Ok(pages)
    }

    fn wrap_pages(&self, items: PageList) -> Vec<Page<'_>> {
        items
            .into_iter()
            .enumerate()
            .map(|(idx, (id, inherited_fonts))| Page::new(self, id, idx, inherited_fonts))
            .collect()
    }

    /// Extracts plain text across pages, skipping empty pages and joining non-empty trimmed pages
    /// with `"\n\n"`.
    ///
    /// If `page_limit` is `Some(n)` with `n > 0`, only the first `n` pages are processed; `None`
    /// or `Some(0)` processes all pages.
    ///
    /// PHP equivalent: `Document::getText(?int $pageLimit = null)`.
    pub fn get_text(&self, page_limit: Option<usize>) -> Result<String, PdfError> {
        let pages = self.get_pages()?;
        let take_count = match page_limit {
            Some(n) if n > 0 => n.min(pages.len()),
            _ => pages.len(),
        };

        let mut tokens = 0;
        let mut total = 0;
        let mut texts = Vec::with_capacity(take_count);
        let work = crate::budget::Extraction::new(self.config());
        for page in pages.into_iter().take(take_count) {
            work.tokens.set(0);
            work.bytes.set(total);
            let raw = page.text_counted(&work);
            work.check()?;
            crate::budget::charge(
                &mut tokens,
                work.tokens.get(),
                self.config.max_total_tokens(),
                crate::LimitKind::TotalTokens,
            )?;

            crate::budget::charge(
                &mut total,
                raw.len().saturating_add(usize::from(!texts.is_empty()) * 2),
                16 * 1024 * 1024,
                crate::LimitKind::TextBytes,
            )?;
            let trimmed = trim_php_ascii_ws(&raw);
            if !trimmed.is_empty() {
                texts.push(trimmed.to_owned());
            }
        }

        Ok(texts.join("\n\n"))
    }

    /// Returns document metadata combining the trailer's `/Info` dictionary, the `Pages` count,
    /// and any extracted XMP metadata packets.
    ///
    /// PHP equivalent: `Document::getDetails()`.
    #[must_use]
    pub fn get_details(&self) -> BTreeMap<String, MetadataValue> {
        let mut details = BTreeMap::new();

        if let Some(info_obj) = self.resolve_object(self.trailer.get("Info")) {
            let info_details = info_obj
                .header()
                .details_with_resolver(&|ref_id| self.object_details(ref_id, false), true);
            for (k, v) in info_details {
                details.insert(k, v);
            }
        }

        let page_count = i64::try_from(
            self.page_count
                .unwrap_or_else(|| self.get_pages().map_or(0, |p| p.len())),
        )
        .unwrap_or(i64::MAX);
        details.insert("Pages".to_owned(), MetadataValue::Integer(page_count));

        for (k, v) in &self.xmp_metadata {
            details.insert(k.clone(), v.clone());
        }

        details
    }

    /// Returns `true` if the document's `Producer` metadata starts with `"FPDF"`.
    ///
    /// PHP equivalent: `Page::isFpdf()`.
    #[must_use]
    pub fn is_fpdf(&self) -> bool {
        self.get_details()
            .get("Producer")
            .and_then(MetadataValue::as_str)
            .is_some_and(|p| p.starts_with("FPDF"))
    }
}

/// Trims the exact ASCII whitespace set used by PHP's `trim()` (`" \t\n\r\0\x0B"`).
fn trim_php_ascii_ws(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\n', '\r', '\0', '\x0B'])
}

#[test]
fn shared_form_names() -> Result<(), PdfError> {
    let mut doc = Document::new();
    let page = ObjectId::new(1, 0);
    let form = ObjectId::new(3, 0);
    doc.set_objects(vec![
        PdfObject::new(
            page,
            Header::parse(b"<< /Type /Page /Resources << /XObject 2 0 R >> >>", 32)?,
            None,
        ),
        PdfObject::new(
            ObjectId::new(2, 0),
            Header::parse(b"<< /X 3 0 R /Y 3 0 R >>", 32)?,
            None,
        ),
        PdfObject::new(
            form,
            Header::parse(b"<< /Type /XObject /Subtype /Form >>", 32)?,
            None,
        ),
    ]);
    doc.init()?;
    let set = doc.resources(page, false);
    assert_eq!(set.forms, [form]);
    assert_eq!(set.pairs.len(), 2);
    Ok(())
}
