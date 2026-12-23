//! The namespaces in scope. EXI names have a URI and need no prefix, so
//! SAX input from EXI may need new declarations, and SAX output to EXI
//! has to look up what a prefix stands for.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const XML: &str = "http://www.w3.org/XML/1998/namespace";

/// The prefix and URI of a declaration.
pub(super) type Declared = (String, String);

/// The declarations of each open element.
#[derive(Default)]
pub(super) struct Scope {
    open: Vec<Vec<Declared>>,
}

impl Scope {
    pub(super) fn push(&mut self, declared: Vec<Declared>) {
        self.open.push(declared);
    }

    pub(super) fn pop(&mut self) -> Vec<Declared> {
        self.open.pop().unwrap_or_default()
    }

    pub(super) fn innermost(&self) -> &[Declared] {
        self.open.last().map_or(&[], Vec::as_slice)
    }

    /// Those in scope, the innermost first.
    fn all(&self) -> impl Iterator<Item = &Declared> {
        self.open.iter().rev().flatten()
    }

    /// The URI that `prefix` stands for. The empty prefix is in no
    /// namespace until something declares it.
    pub(super) fn uri(&self, prefix: &str) -> Option<&str> {
        match prefix {
            "xml" => return Some(XML),
            "xmlns" => return None,
            _ => {}
        }
        let found = self.all().find(|(p, _)| p == prefix);
        found.map(|(_, uri)| uri.as_str()).or(match prefix {
            "" => Some(""),
            _ => None,
        })
    }

    /// A prefix for `uri` that no inner element has taken.
    fn prefix(&self, uri: &str, may_be_empty: bool) -> Option<&str> {
        self.all()
            .filter(|(p, u)| u == uri && (may_be_empty || !p.is_empty()))
            .map(|(p, _)| p.as_str())
            .find(|p| self.uri(p) == Some(uri))
    }

    /// The prefix that a name without one gets, which the innermost
    /// element declares if it has to.
    ///
    /// | Name | Prefix |
    /// |---|---|
    /// | in no namespace | none; an element undoes a default namespace |
    /// | in a namespace that has a prefix | that |
    /// | element in any other | none; it declares the default namespace |
    /// | attribute in any other | `ns1`, `ns2` ... |
    pub(super) fn prefix_for(&mut self, uri: &str, element: bool) -> String {
        if uri == XML {
            return "xml".into();
        }
        if uri.is_empty() && !element {
            return String::new();
        }
        if uri.is_empty() && self.uri("") == Some("") {
            return String::new();
        }
        if let Some(prefix) = self.prefix(uri, element) {
            return prefix.into();
        }
        let prefix = match element {
            true => String::new(),
            false => (1..)
                .map(|n| format!("ns{n}"))
                .find(|p| self.uri(p).is_none())
                .expect("a free prefix"),
        };
        if let Some(innermost) = self.open.last_mut() {
            // One the element has already is for another URI, and an
            // element gets its own name first.
            innermost.push((prefix.clone(), uri.into()));
        }
        prefix
    }
}
