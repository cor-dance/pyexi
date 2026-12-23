//! Start tags and the arguments that handlers take for them.

use alloc::string::String;
use alloc::vec::Vec;

use exi::Name;

use crate::dom::inner::qualified;
use crate::value::{ExiPyVal, PyResult};

use super::AttributesImpl::AttributesState;
use super::AttributesNSImpl;
use super::host::{HostRef, dict, new_tuple2};
use super::scope::{Declared, Scope};

/// An element whose attributes are still arriving.
pub(super) struct PendingStartTag {
    pub(super) name: TagName,
    pub(super) declared: Vec<Declared>,
    pub(super) attrs: Vec<(TagName, String)>,
    /// The attributes, by index, whose value is a name, as that of
    /// `xsi:type` is.
    pub(super) qnames: Vec<(usize, TagName)>,
}

pub(super) const XMLNS: &str = "http://www.w3.org/2000/xmlns/";

impl PendingStartTag {
    pub(super) fn new(name: TagName) -> Self {
        let (declared, attrs) = (Vec::new(), Vec::new());
        Self { name, declared, attrs, qnames: Vec::new() }
    }

    /// Gives names the prefixes that EXI left out. The innermost
    /// element of `scope` is this one, and gets the declarations.
    pub(super) fn qualify(&mut self, scope: &mut Scope) {
        self.name.qualify(scope, true);
        for (name, _) in &mut self.attrs {
            // Without namespace support, a declaration has no URI.
            if name.uri != XMLNS && !name.is_declaration() {
                name.qualify(scope, false);
            }
        }
        for (i, mut name) in core::mem::take(&mut self.qnames) {
            name.qualify(scope, false);
            self.attrs[i].1 = name.qname;
        }
    }
}

/// A name in the forms that handlers take it in.
pub(super) struct TagName {
    pub(super) uri: String,
    pub(super) local: String,
    pub(super) qname: String,
}

impl TagName {
    pub(super) fn new(name: Name<'_>) -> Self {
        Self {
            uri: name.uri().into(),
            local: name.local_name().into(),
            qname: qualified(&name),
        }
    }

    fn is_declaration(&self) -> bool {
        self.qname == "xmlns" || self.qname.starts_with("xmlns:")
    }

    fn qualify(&mut self, scope: &mut Scope, element: bool) {
        if let Some((prefix, _)) = self.qname.split_once(':') {
            if scope.uri(prefix) == Some(&self.uri) {
                return;
            }
        }
        self.qname = match scope.prefix_for(&self.uri, element) {
            prefix if prefix.is_empty() => self.local.clone(),
            prefix => prefix + ":" + &self.local,
        };
    }

    /// The `(uri, localname)` tuple, with `None` for no namespace.
    pub(super) fn expanded(&self) -> PyResult<HostRef> {
        new_tuple2(or_none(&self.uri), self.local.as_str().into())
    }
}

/// `None` for an empty string.
pub(super) fn or_none(s: &str) -> ExiPyVal {
    Some(s).filter(|s| !s.is_empty()).into()
}

/// The `attrs` argument of `startElement`.
pub(super) fn attributes(attrs: &[(TagName, String)]) -> PyResult {
    let items = attrs.iter().map(|(n, v)| (n.qname.as_str(), v.as_str()));
    Ok(AttributesState::new(dict(items)?).into_object())
}

/// The `attrs` argument of `startElementNS`.
pub(super) fn attributes_ns(attrs: &[(TagName, String)]) -> PyResult {
    let names = attrs
        .iter()
        .map(|(n, _)| n.expanded())
        .collect::<PyResult<Vec<_>>>()?;
    let names = || names.iter().map(HostRef::as_val);
    let values = names().zip(attrs.iter().map(|(_, v)| v.as_str()));
    let qnames = names().zip(attrs.iter().map(|(n, _)| n.qname.as_str()));
    Ok(AttributesNSImpl::object(dict(values)?, Some(dict(qnames)?)))
}
