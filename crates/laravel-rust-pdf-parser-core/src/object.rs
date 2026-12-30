//! Indirect PDF object representation and `/Type`/`/Subtype` specialization.
//!
//! PHP equivalent: `Smalot\PdfParser\PDFObject` and `PDFObject::factory()`.

use crate::element::{Header, ObjectId};
use crate::font::FontSubtype;

/// Specialized kind of an indirect PDF object determined from its `/Type` and `/Subtype` header
/// entries.
///
/// PHP equivalent: `PDFObject::factory()` subclass dispatch.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ObjectKind {
    /// Generic indirect object (`PDFObject`).
    Generic,
    /// Page tree node (`/Type /Pages`).
    Pages,
    /// Page leaf object (`/Type /Page`).
    Page,
    /// Font encoding dictionary (`/Type /Encoding`).
    Encoding,
    /// Font dictionary (`/Type /Font`) specialized by `/Subtype`.
    Font(FontSubtype),
    /// Form XObject (`/Type /XObject`, `/Subtype /Form`).
    FormXObject,
    /// Image XObject (`/Type /XObject`, `/Subtype /Image`).
    ImageXObject,
}

impl ObjectKind {
    /// Classifies an object from its PDF header dictionary.
    #[must_use]
    pub fn from_header(header: &Header) -> Self {
        let obj_type = header.get("Type").as_name().unwrap_or("");
        let subtype = header.get("Subtype").as_name().unwrap_or("");
        match obj_type {
            "Pages" => Self::Pages,
            "Page" => Self::Page,
            "Encoding" => Self::Encoding,
            "Font" => Self::Font(FontSubtype::from_name(subtype)),
            "" | "XObject" => match subtype {
                "Form" => Self::FormXObject,
                "Image" => Self::ImageXObject,
                _ => Self::Generic,
            },
            _ => Self::Generic,
        }
    }

    /// Returns the PHP-equivalent short class name (`Page`, `Pages`, `FontType1`, `Form`, `Image`,
    /// `Encoding`, `PDFObject`).
    #[must_use]
    pub fn php_class_name(&self) -> &'static str {
        match self {
            Self::Generic => "PDFObject",
            Self::Pages => "Pages",
            Self::Page => "Page",
            Self::Encoding => "Encoding",
            Self::Font(sub) => sub.php_class_name(),
            Self::FormXObject => "Form",
            Self::ImageXObject => "Image",
        }
    }
}

/// An indirect PDF object holding its identifier, header dictionary, and optional decoded stream
/// bytes.
///
/// PHP equivalent: `Smalot\PdfParser\PDFObject`.
#[derive(Clone, Debug)]
pub struct PdfObject {
    content_array: bool,
    id: ObjectId,
    header: Header,
    content: Option<Vec<u8>>,
    kind: ObjectKind,
    remaining_filters: Option<(std::sync::Arc<[String]>, usize)>,
}

impl PdfObject {
    pub(crate) fn is_content_array(&self) -> bool {
        self.content_array
    }
    /// Creates a new indirect PDF object, automatically specializing its [`ObjectKind`] from
    /// `header`.
    ///
    /// PHP equivalent: `PDFObject::factory($document, $header, $content)`.
    #[must_use]
    pub fn new(id: ObjectId, header: Header, content: Option<Vec<u8>>) -> Self {
        let kind = ObjectKind::from_header(&header);
        let content_array = !header.is_empty()
            && header
                .elements()
                .iter()
                .all(|(k, v)| k.bytes().all(|b| b.is_ascii_digit()) && v.as_xref().is_some());
        Self {
            content_array,
            id,
            header,
            content,
            kind,
            remaining_filters: None,
        }
    }

    /// Creates a new indirect PDF object with recorded undecoded/remaining filters.
    #[must_use]
    pub(crate) fn with_remaining_filters(
        id: ObjectId,
        header: Header,
        content: Option<Vec<u8>>,
        remaining_filters: Option<(std::sync::Arc<[String]>, usize)>,
    ) -> Self {
        let kind = ObjectKind::from_header(&header);
        let content_array = !header.is_empty()
            && header
                .elements()
                .iter()
                .all(|(k, v)| k.bytes().all(|b| b.is_ascii_digit()) && v.as_xref().is_some());
        Self {
            content_array,
            id,
            header,
            content,
            kind,
            remaining_filters,
        }
    }

    /// Returns this object's indirect identifier (`N_G`).
    #[must_use]
    pub const fn id(&self) -> ObjectId {
        self.id
    }

    /// Returns this object's dictionary header.
    ///
    /// PHP equivalent: `PDFObject::getHeader()`.
    #[must_use]
    pub fn header(&self) -> &Header {
        &self.header
    }

    /// Returns this object's decoded stream bytes, or `None` when discarded (for example when
    /// `Config::retain_image_content()` is `false`).
    ///
    /// PHP equivalent: `PDFObject::getContent()`.
    #[must_use]
    pub fn content(&self) -> Option<&[u8]> {
        self.content.as_deref()
    }

    /// Returns the specialized [`ObjectKind`] of this object.
    #[must_use]
    pub fn kind(&self) -> &ObjectKind {
        &self.kind
    }

    /// Returns the PHP-equivalent short class name for this object.
    #[must_use]
    pub fn php_class_name(&self) -> &'static str {
        self.kind.php_class_name()
    }

    /// Returns any stream filters that were skipped (for example unimplemented image filters).
    #[must_use]
    pub fn remaining_filters(&self) -> &[String] {
        self.remaining_filters
            .as_ref()
            .map_or(&[], |(filters, start)| &filters[*start..])
    }
}
