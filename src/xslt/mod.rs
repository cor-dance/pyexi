use core::ffi::CStr;

use crate::ffi::{ExiPyModuleDef, ExiPyTypePtr};

#[allow(non_snake_case)]
pub mod Result;
#[allow(non_snake_case)]
pub mod Stylesheet;
#[allow(non_snake_case)]
pub mod XSLTError;

static XSLT_DOC: &CStr = cr#"XSLT 4.0 on exi.dom documents, from XML or EXI.

>>> import exi.dom, exi.xslt
>>> to_list = exi.xslt.Stylesheet('''
...     <xsl:stylesheet version="3.0"
...         xmlns:xsl="http://www.w3.org/1999/XSL/Transform">
...       <xsl:template match="/shop"><ul><xsl:apply-templates/></ul></xsl:template>
...       <xsl:template match="book"><li><xsl:value-of select="."/></li></xsl:template>
...     </xsl:stylesheet>''')
>>> shop = exi.dom.parseString('<shop><book>Emma</book></shop>')
>>> result = to_list.transform(shop)
>>> result.document.toxml()
'<ul><li>Emma</li></ul>'
>>> packet = result.document.toexi()
>>> exi.dom.parseString(packet).documentElement.tagName
'ul'
"#;

static TYPES: &[ExiPyTypePtr] = &[
    ExiPyTypePtr(&XSLTError::TYPE_DEF),
    ExiPyTypePtr(&Result::TYPE_DEF),
    ExiPyTypePtr(&Stylesheet::TYPE_DEF),
    ExiPyTypePtr::NULL,
];

/// Descriptor for the `exi.xslt` submodule.
pub static MODULE: ExiPyModuleDef = ExiPyModuleDef {
    types: TYPES.as_ptr(),
    ..ExiPyModuleDef::new(c"xslt", c"exi.xslt", XSLT_DOC)
};
