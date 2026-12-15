//! PDF object identifiers, elements, headers, and metadata value representation.
//!
//! PHP equivalents: `Header`, `Element*` (`ElementName`, `ElementNumeric`, `ElementBoolean`,
//! `ElementNull`, `ElementMissing`, `ElementString`, `ElementHexa`, `ElementDate`,
//! `ElementArray`, `ElementStruct`, `ElementXRef`).

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::str::FromStr;

use crate::date::PdfDate;
use crate::error::PdfError;
use crate::lexer;

/// Indirect PDF object identifier (`<object_number>_<generation_number>`).
///
/// PHP equivalent: object ID string `"N_G"` used by `Document::getObjectById()` and `ElementXRef`.
///
/// ```
/// use laravel_rust_pdf_parser_core::ObjectId;
///
/// let id = ObjectId::new(12, 0);
/// assert_eq!(id.to_string(), "12_0");
/// assert_eq!("12_0".parse::<ObjectId>().unwrap(), id);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectId {
    /// Indirect object number.
    pub num: u32,
    /// Indirect object generation number.
    pub generation: u16,
}

impl ObjectId {
    /// Creates a new indirect object identifier.
    #[must_use]
    pub const fn new(num: u32, generation: u16) -> Self {
        Self { num, generation }
    }
}

impl fmt::Display for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}_{}", self.num, self.generation)
    }
}

impl FromStr for ObjectId {
    type Err = PdfError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (n, g) = s
            .split_once('_')
            .ok_or_else(|| PdfError::InvalidXref(format!("Invalid object id: {s}")))?;
        let num = n
            .parse::<u32>()
            .map_err(|_| PdfError::InvalidXref(format!("Invalid object number: {s}")))?;
        let generation = g
            .parse::<u16>()
            .map_err(|_| PdfError::InvalidXref(format!("Invalid generation number: {s}")))?;
        Ok(Self { num, generation })
    }
}

/// Structured value returned by `get_details()` on documents, pages, fonts, headers, and XMP.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum MetadataValue {
    /// UTF-8 string value.
    String(String),
    /// Signed integer value (e.g., `Pages` count or integer array entry).
    Integer(i64),
    /// Floating-point number.
    Number(f64),
    /// Boolean value.
    Bool(bool),
    /// Ordered list of values (PDF arrays or XMP `rdf:Bag`/`rdf:Seq`/`rdf:Alt`).
    Array(Vec<MetadataValue>),
    /// Nested key-value map (PDF dictionaries or structured XMP properties).
    Map(BTreeMap<String, MetadataValue>),
    /// Explicit null value.
    Null,
}

impl MetadataValue {
    /// Returns the inner string slice if this value is [`MetadataValue::String`].
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s),
            _ => None,
        }
    }

    /// Returns the inner integer if this value is [`MetadataValue::Integer`].
    #[must_use]
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Integer(i) => Some(*i),
            _ => None,
        }
    }

    /// Returns the inner slice if this value is [`MetadataValue::Array`].
    #[must_use]
    pub fn as_array(&self) -> Option<&[MetadataValue]> {
        match self {
            Self::Array(arr) => Some(arr),
            _ => None,
        }
    }

    /// Returns the inner map if this value is [`MetadataValue::Map`].
    #[must_use]
    pub fn as_map(&self) -> Option<&BTreeMap<String, MetadataValue>> {
        match self {
            Self::Map(map) => Some(map),
            _ => None,
        }
    }
}

/// A parsed PDF object element per ISO 32000-1 §7.3.
///
/// PHP equivalent: `Smalot\PdfParser\Element` and its subclasses.
#[derive(Debug, PartialEq)]
#[non_exhaustive]
pub enum Element {
    /// PDF Name object (`/Name` with leading `/` stripped and `#XX` decoded).
    ///
    /// PHP equivalent: `ElementName`.
    Name(String),
    /// PDF numeric object (integer or real).
    ///
    /// PHP equivalent: `ElementNumeric`.
    Numeric(f64),
    /// PDF boolean object (`true` / `false`).
    ///
    /// PHP equivalent: `ElementBoolean`.
    Boolean(bool),
    /// PDF `null` object.
    ///
    /// PHP equivalent: `ElementNull`.
    Null,
    /// Sentinel returned when a dictionary key or referenced object is absent.
    ///
    /// PHP equivalent: `ElementMissing`.
    Missing,
    /// PDF literal `(...)` or hexadecimal `<...>` string as raw decoded bytes.
    ///
    /// PHP equivalent: `ElementString` / `ElementHexa`.
    String(Vec<u8>),
    /// PDF date string (`D:...`).
    ///
    /// PHP equivalent: `ElementDate`.
    Date(PdfDate),
    /// PDF array `[...]`.
    ///
    /// PHP equivalent: `ElementArray`.
    Array(Vec<Element>),
    /// Nested inline PDF dictionary `<< ... >>`.
    ///
    /// PHP equivalent: `ElementStruct` / `Header`.
    Dict(Header),
    /// Indirect object reference `N G R`.
    ///
    /// PHP equivalent: `ElementXRef`.
    XRef(ObjectId),
}

impl Element {
    /// Returns `true` if this element is [`Element::Missing`].
    #[must_use]
    pub fn is_missing(&self) -> bool {
        matches!(self, Self::Missing)
    }

    /// Returns `true` if this element is [`Element::Null`].
    #[must_use]
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    /// Returns the name if this element is [`Element::Name`].
    #[must_use]
    pub fn as_name(&self) -> Option<&str> {
        match self {
            Self::Name(s) => Some(s),
            _ => None,
        }
    }

    /// Returns the numeric value if this element is [`Element::Numeric`].
    #[must_use]
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Numeric(n) => Some(*n),
            _ => None,
        }
    }

    /// Returns the integer value if this element is a finite [`Element::Numeric`].
    #[must_use]
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            #[allow(clippy::cast_possible_truncation)]
            Self::Numeric(n) if n.is_finite() => Some(*n as i64),
            _ => None,
        }
    }

    /// Returns the non-negative `usize` if this element is a non-negative finite [`Element::Numeric`].
    #[must_use]
    pub fn as_usize(&self) -> Option<usize> {
        self.as_i64().and_then(|v| usize::try_from(v).ok())
    }

    /// Returns the boolean value if this element is [`Element::Boolean`].
    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Boolean(b) => Some(*b),
            _ => None,
        }
    }

    /// Returns raw string bytes if this element is [`Element::String`].
    #[must_use]
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::String(b) => Some(b),
            _ => None,
        }
    }

    /// Returns the date if this element is [`Element::Date`].
    #[must_use]
    pub fn as_date(&self) -> Option<PdfDate> {
        match self {
            Self::Date(d) => Some(*d),
            _ => None,
        }
    }

    /// Returns the array items if this element is [`Element::Array`].
    #[must_use]
    pub fn as_array(&self) -> Option<&[Element]> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    /// Extracts the inner [`Header`] if this element is [`Element::Dict`], moving without cloning.
    #[must_use]
    pub(crate) fn take_dict(&mut self) -> Option<Header> {
        match self {
            Self::Dict(h) => Some(std::mem::take(h)),
            _ => None,
        }
    }

    /// Extracts the inner items if this element is [`Element::Array`], moving without cloning.
    #[must_use]
    pub(crate) fn take_array(&mut self) -> Option<Vec<Element>> {
        match self {
            Self::Array(items) => Some(std::mem::take(items)),
            _ => None,
        }
    }

    /// Extracts the inner name if this element is [`Element::Name`], moving without cloning.
    #[must_use]
    pub(crate) fn take_name(&mut self) -> Option<String> {
        match self {
            Self::Name(s) => Some(std::mem::take(s)),
            _ => None,
        }
    }

    /// Returns the nested dictionary header if this element is [`Element::Dict`].
    #[must_use]
    pub fn as_dict(&self) -> Option<&Header> {
        match self {
            Self::Dict(h) => Some(h),
            _ => None,
        }
    }

    /// Returns the object ID if this element is [`Element::XRef`].
    #[must_use]
    pub fn as_xref(&self) -> Option<ObjectId> {
        match self {
            Self::XRef(id) => Some(*id),
            _ => None,
        }
    }

    /// Checks equality against a string or integer representation, matching PHP's `Element::equals()`.
    ///
    /// [`Element::Missing`] always returns `false`. [`Element::XRef`] matches both `"N_G"` and `"N"`.
    #[must_use]
    pub fn equals_str(&self, expected: &str) -> bool {
        match self {
            Self::Missing => false,
            Self::XRef(id) => id.to_string() == expected || id.num.to_string() == expected,
            _ => self.to_pdf_string() == expected,
        }
    }

    /// Converts this element to its string representation, matching PHP's `Element::__toString()`.
    #[must_use]
    pub fn to_pdf_string(&self) -> String {
        self.to_pdf_string_bounded(0)
    }

    fn to_pdf_string_bounded(&self, depth: usize) -> String {
        const MAX_DEPTH: usize = 128;
        match self {
            Self::Name(s) => s.clone(),
            Self::Numeric(n) => format_pdf_number(*n),
            Self::Boolean(b) => if *b { "true" } else { "false" }.to_owned(),
            Self::Null => "null".to_owned(),
            Self::Missing => String::new(),
            Self::String(bytes) => String::from_utf8_lossy(bytes).into_owned(),
            Self::Date(d) => d.to_string(),
            Self::Array(items) => {
                if depth >= MAX_DEPTH {
                    return String::new();
                }
                items
                    .iter()
                    .map(|el| el.to_pdf_string_bounded(depth + 1))
                    .collect::<Vec<_>>()
                    .join(",")
            }
            Self::Dict(_) => String::new(),
            Self::XRef(id) => format!("#Obj#{id}"),
        }
    }

    /// Converts an [`Element::Array`] into a list of [`MetadataValue`] entries.
    ///
    /// PHP equivalent: `ElementArray::getDetails(bool $deep = true)`.
    #[must_use]
    pub fn array_details(
        items: &[Element],
        resolver: &dyn Fn(ObjectId) -> Option<BTreeMap<String, MetadataValue>>,
        deep: bool,
    ) -> Vec<MetadataValue> {
        Self::array_details_bounded(items, resolver, deep, 0)
    }

    fn array_details_bounded(
        items: &[Element],
        resolver: &dyn Fn(ObjectId) -> Option<BTreeMap<String, MetadataValue>>,
        deep: bool,
        depth: usize,
    ) -> Vec<MetadataValue> {
        const MAX_DEPTH: usize = 128;
        if depth >= MAX_DEPTH {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            match item {
                Self::Numeric(n) => {
                    if n.is_finite() && n.fract() == 0.0 && *n >= i64::MIN as f64 && *n <= i64::MAX as f64 {
                        #[allow(clippy::cast_possible_truncation)]
                        out.push(MetadataValue::Integer(*n as i64));
                    } else {
                        out.push(MetadataValue::Number(*n));
                    }
                }
                Self::Boolean(b) => out.push(MetadataValue::Bool(*b)),
                Self::Null => out.push(MetadataValue::Null),
                Self::Missing => {}
                Self::Name(s) => out.push(MetadataValue::String(s.clone())),
                Self::String(bytes) => {
                    out.push(MetadataValue::String(bytes_to_detail_string(bytes)));
                }
                Self::Date(d) => out.push(MetadataValue::String(d.to_string())),
                Self::Array(sub) => {
                    if deep {
                        out.push(MetadataValue::Array(Self::array_details_bounded(
                            sub,
                            resolver,
                            true,
                            depth + 1,
                        )));
                    }
                }
                Self::Dict(h) => {
                    if deep {
                        let mut sub_map = BTreeMap::new();
                        let mut visited = HashSet::new();
                        h.collect_details(&mut sub_map, resolver, true, &mut visited, depth + 1);
                        out.push(MetadataValue::Map(sub_map));
                    }
                }
                Self::XRef(id) => {
                    if deep && let Some(map) = resolver(*id) {
                        out.push(MetadataValue::Map(map));
                    }
                }
            }
        }
        out
    }
}

impl fmt::Display for Element {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_pdf_string())
    }
}

/// Iterative `Drop` prevents stack overflow when freeing deeply nested PDF arrays/dictionaries
/// (up to `max_nesting_depth = 5000`).
impl Drop for Element {
    fn drop(&mut self) {
        let mut stack: Vec<Element> = Vec::new();
        match self {
            Self::Array(items) => stack.append(items),
            Self::Dict(header) => {
                for (_, v) in header.entries.drain(..) {
                    stack.push(v);
                }
            }
            _ => return,
        }
        while let Some(mut el) = stack.pop() {
            match &mut el {
                Self::Array(items) => stack.append(items),
                Self::Dict(header) => {
                    for (_, v) in header.entries.drain(..) {
                        stack.push(v);
                    }
                }
                _ => {}
            }
        }
    }
}

/// Iterative `Clone` prevents stack overflow when cloning deeply nested PDF arrays/dictionaries.
impl Clone for Element {
    fn clone(&self) -> Self {
        enum Task<'a> {
            Visit(&'a Element),
            BuildArray(usize),
            BuildDict(Vec<String>),
        }

        let mut tasks: Vec<Task<'_>> = vec![Task::Visit(self)];
        let mut results: Vec<Element> = Vec::new();

        while let Some(task) = tasks.pop() {
            match task {
                Task::Visit(el) => match el {
                    Self::Name(s) => results.push(Self::Name(s.clone())),
                    Self::Numeric(n) => results.push(Self::Numeric(*n)),
                    Self::Boolean(b) => results.push(Self::Boolean(*b)),
                    Self::Null => results.push(Self::Null),
                    Self::Missing => results.push(Self::Missing),
                    Self::String(b) => results.push(Self::String(b.clone())),
                    Self::Date(d) => results.push(Self::Date(*d)),
                    Self::XRef(id) => results.push(Self::XRef(*id)),
                    Self::Array(items) => {
                        tasks.push(Task::BuildArray(items.len()));
                        for item in items.iter().rev() {
                            tasks.push(Task::Visit(item));
                        }
                    }
                    Self::Dict(header) => {
                        let keys: Vec<String> = header.entries.iter().map(|(k, _)| k.clone()).collect();
                        tasks.push(Task::BuildDict(keys));
                        for (_, val) in header.entries.iter().rev() {
                            tasks.push(Task::Visit(val));
                        }
                    }
                },
                Task::BuildArray(len) => {
                    let start = results.len().saturating_sub(len);
                    let items = results.split_off(start);
                    results.push(Self::Array(items));
                }
                Task::BuildDict(keys) => {
                    let start = results.len().saturating_sub(keys.len());
                    let vals = results.split_off(start);
                    let entries = keys.into_iter().zip(vals).collect();
                    results.push(Self::Dict(Header::from_entries(entries)));
                }
            }
        }

        results.pop().unwrap_or(Self::Missing)
    }
}

/// Formats a PDF number without a trailing `.0` for exact integers.
pub(crate) fn format_pdf_number(n: f64) -> String {
    if !n.is_finite() {
        return "0".to_owned();
    }
    if n == 0.0 {
        return "0".to_owned();
    }
    if n.fract() == 0.0 && n >= i64::MIN as f64 && n <= i64::MAX as f64 {
        #[allow(clippy::cast_possible_truncation)]
        return (n as i64).to_string();
    }
    // Trim trailing fractional zeros while preserving precision.
    let s = format!("{n}");
    s
}

/// Converts raw PDF string bytes for `getDetails()`: valid UTF-8 stays UTF-8, otherwise converts
/// from `PDFDocEncoding`.
pub(crate) fn bytes_to_detail_string(bytes: &[u8]) -> String {
    let cleaned = strip_backslash_cr(bytes);
    if let Ok(s) = std::str::from_utf8(&cleaned) {
        s.to_owned()
    } else {
        crate::encoding::convert_pdf_doc_to_utf8(&cleaned)
    }
}

fn strip_backslash_cr(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && bytes.get(i + 1) == Some(&b'\r') {
            i += 2;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

/// An ordered PDF dictionary (or indexed element map).
///
/// PHP equivalent: `Smalot\PdfParser\Header`.
///
/// ```
/// use laravel_rust_pdf_parser_core::Header;
///
/// let header = Header::parse(b"<< /Type /Page /Count 3 >>", 64).unwrap();
/// assert_eq!(header.get("Type").as_name(), Some("Page"));
/// assert_eq!(header.get("Count").as_i64(), Some(3));
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Header {
    entries: Vec<(String, Element)>,
}

impl Header {
    /// Creates an empty header dictionary.
    #[must_use]
    pub fn new() -> Self {
        Self { entries: Vec::new() }
    }

    /// Creates a header from an ordered list of `(key, element)` pairs.
    #[must_use]
    pub fn from_entries(entries: Vec<(String, Element)>) -> Self {
        Self { entries }
    }

    /// Parses a PDF dictionary `<< ... >>` or array `[...]` into a [`Header`].
    ///
    /// PHP equivalent: `Header::parse(string $content, Document $document, int &$position = 0)`.
    pub fn parse(input: &[u8], max_nesting_depth: usize) -> Result<Self, PdfError> {
        let (header, _) = lexer::parse_header(input, max_nesting_depth)?;
        Ok(header)
    }

    /// Inserts or replaces a key in the header dictionary.
    pub fn set(&mut self, key: impl Into<String>, value: Element) {
        let key = key.into();
        if let Some(existing) = self.entries.iter_mut().find(|(k, _)| k == &key) {
            existing.1 = value;
        } else {
            self.entries.push((key, value));
        }
    }

    /// Returns `true` if `key` is present in this header.
    ///
    /// PHP equivalent: `Header::has(string $name)`.
    #[must_use]
    pub fn has(&self, key: &str) -> bool {
        self.entries.iter().any(|(k, _)| k == key)
    }

    /// Returns the element for `key`, or [`Element::Missing`] if absent.
    ///
    /// PHP equivalent: `Header::get(string $name)` (without indirect resolution; see
    /// [`crate::Document::resolve_object`] for indirect resolution).
    #[must_use]
    pub fn get(&self, key: &str) -> &Element {
        static MISSING: Element = Element::Missing;
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map_or(&MISSING, |(_, v)| v)
    }

    /// Returns `true` if this header has no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns the number of entries in this header.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns all `(key, element)` entries in insertion order.
    ///
    /// PHP equivalent: `Header::getElements()`.
    #[must_use]
    pub fn elements(&self) -> &[(String, Element)] {
        &self.entries
    }

    /// Returns a details map for this header without resolving indirect references.
    ///
    /// PHP equivalent: `Header::getDetails(bool $deep = true)`.
    #[must_use]
    pub fn details(&self, deep: bool) -> BTreeMap<String, MetadataValue> {
        self.details_with_resolver(&|_| None, deep)
    }

    /// Returns a details map for this header, resolving indirect object references via `resolver`.
    #[must_use]
    pub fn details_with_resolver(
        &self,
        resolver: &dyn Fn(ObjectId) -> Option<BTreeMap<String, MetadataValue>>,
        deep: bool,
    ) -> BTreeMap<String, MetadataValue> {
        let mut out = BTreeMap::new();
        let mut visited = HashSet::new();
        self.collect_details(&mut out, resolver, deep, &mut visited, 0);
        out
    }

    fn collect_details(
        &self,
        out: &mut BTreeMap<String, MetadataValue>,
        resolver: &dyn Fn(ObjectId) -> Option<BTreeMap<String, MetadataValue>>,
        deep: bool,
        visited: &mut HashSet<ObjectId>,
        depth: usize,
    ) {
        const MAX_DEPTH: usize = 128;
        if depth >= MAX_DEPTH {
            return;
        }
        for (key, value) in &self.entries {
            match value {
                Element::Missing => {}
                Element::Dict(sub) => {
                    if deep {
                        let mut sub_map = BTreeMap::new();
                        sub.collect_details(&mut sub_map, resolver, true, visited, depth + 1);
                        out.insert(key.clone(), MetadataValue::Map(sub_map));
                    }
                }
                Element::Array(items) => {
                    if deep {
                        out.insert(
                            key.clone(),
                            MetadataValue::Array(Element::array_details_bounded(
                                items,
                                resolver,
                                true,
                                depth + 1,
                            )),
                        );
                    }
                }
                Element::XRef(id) => {
                    if deep && visited.insert(*id) {
                        if let Some(obj_details) = resolver(*id) {
                            out.insert(key.clone(), MetadataValue::Map(obj_details));
                        }
                        visited.remove(id);
                    }
                }
                Element::String(bytes) => {
                    out.insert(key.clone(), MetadataValue::String(bytes_to_detail_string(bytes)));
                }
                Element::Date(d) => {
                    out.insert(key.clone(), MetadataValue::String(d.to_string()));
                }
                Element::Name(s) => {
                    out.insert(key.clone(), MetadataValue::String(s.clone()));
                }
                Element::Numeric(n) => {
                    out.insert(key.clone(), MetadataValue::String(format_pdf_number(*n)));
                }
                Element::Boolean(b) => {
                    out.insert(
                        key.clone(),
                        MetadataValue::String(if *b { "true" } else { "false" }.to_owned()),
                    );
                }
                Element::Null => {
                    out.insert(key.clone(), MetadataValue::String("null".to_owned()));
                }
            }
        }
    }
}
