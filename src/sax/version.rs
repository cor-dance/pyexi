//! The `version` arguments: which format to read or write, by name.

use core::ffi::CStr;

use crate::value::{ExiPyVal, PyError, PyResult};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Version {
    Xml10,
    Xml11,
    Exi1,
    Exi2,
}

impl Version {
    /// What an `EXIGenerator` writes unless told otherwise. To be
    /// `Exi2` once that is no longer a draft, and then a reader without
    /// a version has to detect it too.
    pub(crate) const EXI: Self = Self::Exi1;

    /// Reads the argument of a reader. `None` is to detect the format.
    fn arg(version: &ExiPyVal) -> PyResult<Option<Self>> {
        let msg =
            c"version must be 'xml1.0', 'xml1.1', 'exi1', 'exi2' or None";
        let all = [Self::Xml10, Self::Xml11, Self::Exi1, Self::Exi2];
        Self::one_of(version, &all, msg)
    }

    /// Reads the `version` of a reader, whose other two arguments are
    /// for EXI 2 alone.
    pub(crate) fn reader_arg(
        [version, known, skip_missing]: [&ExiPyVal; 3],
    ) -> PyResult<Option<Self>> {
        let version = Self::arg(version)?;
        let is_given = |v: &ExiPyVal| v.set().is_some();
        if version != Some(Self::Exi2)
            && (is_given(known) || is_given(skip_missing))
        {
            let msg = c"known and skip_missing need version='exi2'";
            return Err(PyError::type_error(msg));
        }
        Ok(version)
    }

    pub(super) fn exi_arg(version: &ExiPyVal) -> PyResult<Self> {
        let msg = c"version must be 'exi1' or 'exi2': XMLGenerator writes XML";
        let version = Self::one_of(version, &[Self::Exi1, Self::Exi2], msg)?;
        Ok(version.unwrap_or(Self::EXI))
    }

    pub(super) fn xml_arg(version: &ExiPyVal) -> PyResult<Self> {
        let msg =
            c"version must be 'xml1.0' or 'xml1.1': EXIGenerator writes EXI";
        let version = Self::one_of(version, &[Self::Xml10, Self::Xml11], msg)?;
        Ok(version.unwrap_or(Self::Xml10))
    }

    fn one_of(
        version: &ExiPyVal,
        allowed: &[Self],
        msg: &'static CStr,
    ) -> PyResult<Option<Self>> {
        let Some(version) = version.given() else { return Ok(None) };
        let name = version.text(c"version must be str or None")?;
        let found = allowed.iter().find(|v| v.name() == name);
        found.copied().map(Some).ok_or(PyError::value_error(msg))
    }

    fn name(self) -> &'static str {
        match self {
            Self::Xml10 => "xml1.0",
            Self::Xml11 => "xml1.1",
            Self::Exi1 => "exi1",
            Self::Exi2 => "exi2",
        }
    }

    pub(crate) fn is_exi(self) -> bool {
        matches!(self, Self::Exi1 | Self::Exi2)
    }
}
