"""Runs the QT4CG test suites through exi.xpath, exi.xquery and exi.xslt.

    git clone --depth 1 https://github.com/qt4cg/qt4tests target/qt4tests
    git clone --depth 1 https://github.com/qt4cg/xslt40-test target/xslt40-test
    python tests/qt4/run.py                     # everything
    python tests/qt4/run.py xpath --set fn-abs  # one set, with the reasons
    python tests/qt4/run.py --update            # rewrite known/*.txt

QT4TESTS and XSLT40TEST name other checkouts.

| Verdict | Meaning |
|---|---|
| pass | The assertions hold for the Python result |
| typed | They hold only before the result becomes Python objects, which have no xs:date or xs:float |
| fail | They do not hold, or the case crashed or took too long |
| skip | exi, or its Python API, lacks something the case needs |
| other | The case is for another language or version |

known/*.txt lists the failures of each suite. A failure that is not listed
is an error, and so is a listed case that no longer fails, so that the lists
can only shrink. They belong to the revisions in known/revisions.txt.
"""

import argparse
import collections
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import re
import resource
import signal
import subprocess
import sys
from urllib.parse import unquote, urljoin, urlsplit
import xml.etree.ElementTree as ElementTree

ROOT = Path(__file__).resolve().parents[2]
KNOWN = Path(__file__).with_name("known")
SUITES = {
    "xpath": os.environ.get("QT4TESTS", ROOT / "target/qt4tests"),
    "xquery": os.environ.get("QT4TESTS", ROOT / "target/qt4tests"),
    "xslt": os.environ.get("XSLT40TEST", ROOT / "target/xslt40-test"),
}
SECONDS = 20
MEMORY = 3 << 30
FN = "http://www.w3.org/2005/xpath-functions"
ERR = "{http://www.w3.org/2005/xqt-errors}"
XSL = "{http://www.w3.org/1999/XSL/Transform}"

SPECS = {
    "xpath": {"XP20+", "XP30+", "XP31+", "XP40+", "XP40"},
    "xquery": {"XQ10+", "XQ30+", "XQ31+", "XQ40+", "XQ40"},
    "xslt": {"XSLT10+", "XSLT20+", "XSLT30+", "XSLT40+", "XSLT40"},
}
FEATURES = {
    "higherOrderFunctions", "moduleImport", "serialization",
    "collection-stability", "namespace-axis",
    "fn-transform-XSLT", "fn-transform-XSLT30",
}


class Skip(Exception):
    """exi or its API lacks something."""


class Other(Exception):
    """The case is not for this processor."""


class Fail(Exception):
    """An assertion does not hold."""


# The catalogs


class Catalog:
    """An XML file without its namespace, and the prefixes in scope."""

    def __init__(self, path):
        self.path = Path(path)
        self.prefixes = {}
        scopes, added = [{}], []
        events = ("start-ns", "start", "end")
        for event, item in ElementTree.iterparse(self.path, events):
            if event == "start-ns":
                added.append(item)
            elif event == "start":
                scopes.append({**scopes[-1], **dict(added)})
                added = []
                self.prefixes[item] = scopes[-1]
                item.tag = item.tag.rpartition("}")[2]
                self.root = self.root if len(scopes) > 2 else item
            else:
                scopes.pop()

    root = None

    def name(self, element, text):
        """A QName in the catalog, as local or {uri}local."""
        if text.startswith("Q{"):
            return text[1:]
        prefix, colon, local = text.strip().rpartition(":")
        uri = self.prefixes[element].get(prefix) if colon else None
        return f"{{{uri}}}{local}" if uri else local

    def namespaces(self, element):
        return {p: u for p, u in self.prefixes[element].items()
                if p and p != "xml"}


def content(element):
    return "".join(element.itertext())


def url(path):
    return Path(os.path.normpath(path)).as_uri()


def test_sets(suite):
    root = Path(SUITES[suite])
    catalog = Catalog(root / "catalog.xml")
    return [(s.get("name"), root / s.get("file"))
            for s in catalog.root.iter("test-set")]


def read(path, encoding=None):
    if not path.is_file():
        raise Skip(f"no file {path.name}")
    return decoded(path.read_bytes(), encoding)


def decoded(data, encoding=None):
    """Text, if the data is in an encoding other than UTF-8."""
    head = re.match(rb"""<\?xml[^>]*?(\sencoding=["']([\w.-]+)["'])""", data)
    if data.startswith((b"\xff\xfe", b"\xfe\xff")):
        encoding = "utf-16"
    elif head:
        encoding = head[2].decode()
    if (encoding or "utf-8").lower() == "utf-8":
        return data
    try:
        text = data.decode(encoding)
    except (LookupError, UnicodeDecodeError):
        return data
    # Text has no encoding, so the declaration must not name one.
    return re.sub(r"""^(<\?xml[^>]*?)\sencoding=["'][\w.-]+["']""", r"\1", text)


def as_text(data):
    return data if isinstance(data, str) else data.decode("utf-8", "replace")


def is_text(data):
    try:
        as_bytes = data.encode() if isinstance(data, str) else data
        as_bytes.decode()
        return True
    except UnicodeDecodeError:
        return False


def add_resource(documents, folder, item):
    data = read(folder / item.get("file"), item.get("encoding"))
    # `documents` takes text in UTF-8, XML and EXI.
    if is_text(data):
        documents[urljoin(url(folder) + "/", item.get("uri"))] = data


def documents_named(data, base, found):
    """Adds the files named in `data`, and those that they name, by URI."""
    for ref in set(re.findall(r"""[^'"<>{}()\s,=]+\.\w+""", as_text(data))):
        try:
            uri = urljoin(base, ref).partition("#")[0]
            parts = urlsplit(uri)
        except ValueError:
            continue
        path = Path(unquote(parts.path))
        if parts.scheme != "file" or uri in found or len(found) > 200:
            continue
        if path.is_file() and path.stat().st_size < 16 << 20:
            data = read(path)
            if is_text(data):
                found[uri] = data
                if len(data) < 1 << 20:
                    documents_named(data, uri, found)


# Assertions


class Checker:
    """Checks a result. Subclasses say how to evaluate and serialize."""

    def __init__(self, catalog, error, value, wrapped_only=False):
        self.catalog = catalog
        self.error = error
        self.value = value
        self.wrapped_only = wrapped_only
        self.typed = False

    def typed_query(self, expression, element):
        """Evaluates with a $result that never was a Python object."""
        raise Skip("no query to wrap")

    def serialized(self):
        raise Skip("serialization")

    def evaluate(self, expression, element, **variables):
        from exi import xpath

        value = self.value
        node = value[0] if len(value) == 1 else None
        context = None if isinstance(node, (list, dict, tuple)) else node
        return xpath.evaluate(
            expression, context, self.catalog.namespaces(element),
            {"result": value, **variables})

    def holds(self, expression, element):
        """Tries the Python result first, then the typed one."""
        reason = None
        if not self.wrapped_only:
            try:
                if self.evaluate(f"boolean({expression})", element) == [True]:
                    return
                reason = Fail(f"{expression[:200]}: got {self.value!r:.300}")
            except (ArithmeticError, TypeError, ValueError) as e:
                reason = Fail(f"{expression[:200]}: {e!r}")
            except Exception as e:
                reason = Fail(f"{expression[:200]}: {e}")
        try:
            if self.typed_query(f"boolean({expression})", element) == [True]:
                self.typed = True
                return
        except Skip:
            if reason is None:
                raise Skip("a result without a Python value") from None
        except Exception as e:
            reason = reason or Fail(f"{expression[:200]}: {e}")
        raise reason or Fail(f"{expression[:200]} is false")

    def check(self, element):
        method = getattr(self, "on_" + element.tag.replace("-", "_"), None)
        if self.error is not None and element.tag not in (
                "all-of", "any-of", "not", "error",
                "assert-serialization-error", "serialization-error"):
            raise Fail(f"{element.tag}: {self.error}")
        if method is None:
            raise Skip(f"assertion {element.tag}")
        method(element)

    def on_all_of(self, element):
        skipped = None
        for child in element:
            try:
                self.check(child)
            except Skip as e:
                skipped = e
        if skipped:
            raise skipped

    def on_any_of(self, element):
        reasons = []
        for child in element:
            try:
                return self.check(child)
            except (Fail, Skip) as e:
                reasons.append(e)
        for e in reasons:
            if isinstance(e, Skip):
                raise e
        raise Fail(" / ".join(map(str, reasons)))

    def on_not(self, element):
        try:
            self.check(element[0])
        except Fail:
            return
        raise Fail("the negated assertion holds")

    def has_code(self, error, element):
        code = element.get("code")
        want = self.catalog.name(element, code).removeprefix(ERR)
        got = str(getattr(error, "code", None)).removeprefix("Q")
        got = got.removeprefix(ERR)
        return want in (got, "*") or want.rpartition("}")[2] == got

    def on_error(self, element):
        error = self.error
        if error is None and element.get("code").startswith(("SE", "*")):
            try:
                self.serialized()
            except Skip:
                pass
            except Exception as e:
                error = e
        if error is None:
            raise Fail(f"expected {element.get('code')}, "
                       f"got {self.value!r:.300}")
        if not self.has_code(error, element):
            raise Fail(f"expected {element.get('code')}, got {error}")

    def on_assert_serialization_error(self, element):
        error = self.error
        if error is None:
            try:
                self.serialized()
            except Skip:
                raise
            except Exception as e:
                error = e
        if error is None or not self.has_code(error, element):
            raise Fail(f"expected {element.get('code')}, got {error}")

    on_serialization_error = on_assert_serialization_error

    def on_assert(self, element):
        self.holds(f"({content(element)}\n)", element)

    def on_assert_true(self, element):
        self.holds("$result instance of xs:boolean and $result", element)

    def on_assert_false(self, element):
        self.holds("$result instance of xs:boolean and not($result)", element)

    def on_assert_empty(self, element):
        self.holds("empty($result)", element)

    def on_assert_count(self, element):
        self.holds(f"count($result) eq ({content(element)})", element)

    def on_assert_type(self, element):
        self.holds(f"$result instance of {content(element)}", element)

    def on_assert_eq(self, element):
        self.holds(f"$result eq ({content(element)}\n)", element)

    def on_assert_deep_eq(self, element):
        self.holds(f"deep-equal($result, ({content(element)}\n))", element)

    def on_assert_permutation(self, element):
        self.holds(
            f"let $w := ({content(element)}\n) return "
            "count($w) = count($result) and (every $v in $w satisfies "
            "count($w[deep-equal(., $v)]) = count($result[deep-equal(., $v)]))",
            element)

    def on_assert_string_value(self, element, default="false"):
        want = content(element)
        value = "string-join($result ! string(), ' ')"
        if element.get("normalize-space", default) in ("true", "1"):
            value = f"normalize-space({value})"
            want = " ".join(want.split())
        # Codepoints, so that no quoting is needed.
        points = ",".join(str(ord(c)) for c in want)
        self.holds(f"{value} eq codepoints-to-string(({points}))", element)

    def expected(self, element):
        if element.get("file"):
            data = read(self.catalog.path.parent / element.get("file"))
            return as_text(data).removeprefix("\ufeff")
        return content(element)

    def on_assert_xml(self, element):
        want = fragment(self.expected(element))
        if want is None:
            raise Skip("the expected XML does not parse")
        same = ("deep-equal($result ! (if (. instance of document-node()) "
                "then node() else .), $expected)")
        reason = ""
        if not self.wrapped_only:
            if self.evaluate(same, element, expected=want) == [True]:
                return
            reason = f"got {self.value!r:.300}"
        try:
            text = self.serialized()
        except Skip:
            raise Fail(f"assert-xml: {reason}") from None
        except Exception as e:
            raise Fail(f"assert-xml: {e}") from None
        got = fragment(text)
        if got is None or not deep_equal(got, want):
            raise Fail(f"assert-xml: got {text:.300}")

    def on_serialization_matches(self, element):
        from exi import xpath

        try:
            text = self.serialized()
        except Skip:
            raise
        except Exception as e:
            raise Fail(f"serialization: {e}") from None
        found = xpath.evaluate("matches($s, $re, $flags)", variables={
            "s": text, "re": content(element),
            "flags": element.get("flags", "")})
        if found != [True]:
            raise Fail(f"{content(element)[:200]!r} not in {text!r:.300}")

    def on_assert_serialization(self, element):
        try:
            text = self.serialized()
        except Skip:
            raise
        except Exception as e:
            raise Fail(f"serialization: {e}") from None
        want = self.expected(element)
        if want.split() == text.split():
            return
        want, got = fragment(want), fragment(text)
        if None in (want, got) or not deep_equal(got, want):
            raise Fail(f"serialization: got {text!r:.300}")



def fragment(text):
    """The nodes of a piece of XML, or None."""
    from exi import dom

    text = re.sub(r"^\s*<\?xml\b.*?\?>", "", text, flags=re.S)
    text = re.sub(r"^\s*<!DOCTYPE[^>\[]*>", "", text)
    try:
        doc = dom.parseString(f"<w>{text}</w>")
    except dom.DOMException:
        try:
            return list(dom.parseString(text).childNodes)
        except dom.DOMException:
            return None
    nodes = list(doc.documentElement.childNodes)
    if any(n.nodeType == dom.ELEMENT_NODE for n in nodes):
        # White space around the root element is not part of it.
        while nodes and nodes[0].nodeType == dom.TEXT_NODE \
                and not nodes[0].data.strip():
            nodes.pop(0)
        while nodes and nodes[-1].nodeType == dom.TEXT_NODE \
                and not nodes[-1].data.strip():
            nodes.pop()
    return nodes


def deep_equal(a, b):
    from exi import xpath

    return xpath.evaluate(
        "deep-equal($a, $b)", variables={"a": a, "b": b}) == [True]


def without_value(error):
    """Whether the query worked, but Python cannot hold its result."""
    return any(part in str(error) for part in (
        "which Python cannot call", "document cannot hold", "one key in"))


# XPath and XQuery


class QueryChecker(Checker):
    def __init__(self, *args, case, **kwargs):
        super().__init__(*args, **kwargs)
        self.case = case

    def typed_query(self, expression, element):
        if self.case.prolog:
            raise Skip("a prolog")
        names = self.catalog.namespaces(element)
        query = f"let $result := (\n{self.case.query}\n) return {expression}"
        return self.case.run(query, names)

    def serialized(self):
        if self.case.suite == "xpath":
            raise Skip("serialization in XPath")
        return self.case.compile(self.case.query).serialize(
            **self.case.arguments)


class QueryCase:
    def __init__(self, suite, catalog, shared, case):
        self.suite, self.catalog, self.case = suite, catalog, case
        self.needs(catalog.root)
        self.needs(case)
        tests = case.findall("test")
        if len(tests) != 1 or tests[0].get("update"):
            raise Skip("XQuery Update")
        [test] = tests
        folder = catalog.path.parent
        if test.get("file"):
            self.query = (folder / test.get("file")).read_text("utf-8")
        else:
            self.query = content(test)
        plain = re.sub(r"\(:.*?:\)", " ", self.query, flags=re.S).lstrip()
        self.prolog = suite == "xquery" and re.match(
            r"(xquery|declare|import|module)\s", plain)
        self.namespaces = {}
        self.base = url(catalog.path)
        self.context, self.prefix = None, ""
        self.variables, self.documents = {}, {}
        for env in case.findall("environment"):
            where = catalog
            if env.get("ref"):
                where, env = shared.get(env.get("ref"), (None, None))
                if env is None:
                    raise Skip("an unknown environment")
            self.environment(where, env)
        documents_named(self.query, self.base or "", self.documents)
        if suite == "xquery" and not self.prolog:
            # The catalog binds variables that the query does not declare.
            self.prefix = "".join(
                f"declare variable ${'Q' * (name[0] == '{')}{name} external; "
                for name in self.variables)
        self.modules = {}
        for module in case.findall("module"):
            if module.get("uri") in self.modules:
                raise Skip("two modules with one namespace")
            text = (folder / module.get("file")).read_text("utf-8")
            self.modules[module.get("uri")] = text
        self.arguments = {
            "context": self.context, "variables": self.variables,
            "documents": self.documents, "max_items": 1 << 20,
        }

    def needs(self, parent):
        for need in parent.findall("dependency"):
            kind, value = need.get("type"), need.get("value")
            wanted = need.get("satisfied") != "false"
            words = set(value.split())
            if kind == "spec":
                if bool(words & SPECS[self.suite]) != wanted:
                    raise Other(value)
                continue
            have = {
                "feature": value in FEATURES,
                "xml-version": bool(words & {"1.0", "1.0:5+"}),
                "language": value == "en",
                "default-language": value == "en",
            }.get(kind, False)
            if have != wanted:
                raise Skip(f"{'' if wanted else 'no '}{kind} {value}")

    def environment(self, catalog, env):
        from exi import dom, xpath

        folder = catalog.path.parent
        for item in env:
            uri = item.get("uri")
            path = folder / item.get("file", "")
            if item.tag == "namespace":
                self.namespaces[item.get("prefix") or ""] = uri
            elif item.tag == "static-base-uri":
                self.base = None if uri == "#UNDEFINED" else uri
            elif item.tag == "resource":
                add_resource(self.documents, folder, item)
            elif item.tag == "source":
                if item.get("validation") or item.get("mutable"):
                    raise Skip("a source that is validated or changed")
                role = item.get("role")
                if not role:
                    self.documents[uri] = read(path)
                    continue
                try:
                    doc = dom.parseString(read(path))
                except dom.DOMException as e:
                    raise Skip(f"source: {e}") from None
                doc.documentURI = uri or url(path)
                if role == ".":
                    self.context = doc
                else:
                    self.variables[catalog.name(item, role[1:])] = doc
            elif item.tag == "param":
                self.variables[catalog.name(item, item.get("name"))] = (
                    xpath.evaluate(item.get("select"), None,
                                   catalog.namespaces(item)))
            elif item.tag == "context-item":
                [self.context] = xpath.evaluate(item.get("select"))
            elif item.tag == "schema" and uri == FN:
                pass
            elif item.tag == "collation" and item.get("default") != "true":
                pass
            elif item.tag not in ("description", "created", "modified"):
                raise Skip(f"environment {item.tag}")

    def compile(self, query, names=None):
        from exi import xpath, xquery

        names = {**(names or {}), **self.namespaces}
        if self.suite == "xpath":
            return xpath.XPath(query, names, self.base)
        return xquery.XQuery(self.prefix + query, names, self.modules, self.base)

    def run(self, query, names=None):
        return self.compile(query, names).evaluate(**self.arguments)

    def verdict(self):
        from exi import xpath

        error, value, lost = None, [], False
        try:
            value = self.run(self.query)
        except xpath.XPathError as e:
            lost = without_value(e)
            error = None if lost else e
        checker = QueryChecker(self.catalog, error, value, lost, case=self)
        [assertion] = self.case.find("result")
        checker.check(assertion)
        return "typed" if checker.typed else "pass"


# XSLT


class ResultChecker(Checker):
    def __init__(self, catalog, error, result, messages=(), base=""):
        value, lost = [], False
        if error is None:
            try:
                value = result.value
            except Exception as e:
                if not without_value(e):
                    raise
                lost = True
        super().__init__(catalog, error, value, lost)
        self.result, self.base = result, base

    def serialized(self):
        return str(self.result)

    def on_assert_string_value(self, element):
        super().on_assert_string_value(element, "true")

    def typed_query(self, expression, element):
        """What a DOM document cannot hold is still in the text."""
        from exi import xpath

        if not self.wrapped_only:
            raise Skip("no query to wrap")
        query = (f"let $result := parse-xml-fragment($s) "
                 f"return $result ! {expression}")
        text = re.sub(r"^<\?xml\b.*?\?>", "", str(self.result), flags=re.S)
        return xpath.evaluate(
            query, None, self.catalog.namespaces(element), {"s": text})

    def on_assert_result_document(self, element):
        uri = element.get("uri")
        found = self.result.secondary
        result = found.get(uri) or found.get(urljoin(self.base, uri))
        if result is None:
            raise Fail(f"no result {uri}, only {list(found)}")
        for child in element:
            ResultChecker(self.catalog, None, result, base=self.base).check(
                child)

    def on_assert_message(self, element):
        reason = Fail("no message")
        for message in self.result.messages:
            if not len(element):
                return
            checker = Checker(self.catalog, None, [message])
            nodes = fragment(message)
            if nodes is not None and any(n.nodeType != 3 for n in nodes):
                checker = Checker(self.catalog, None, nodes)
            try:
                return checker.check(element[0])
            except Fail as e:
                reason = e
        raise reason


class SheetCase:
    def __init__(self, suite, catalog, shared, case):
        self.catalog, self.case = catalog, case
        self.folder = catalog.path.parent
        for parent in (catalog.root, case):
            for need in parent.findall("dependencies/*"):
                self.need(need)
        self.source = None
        self.main = None
        self.modules, self.documents = {}, {}
        self.params, self.static = {}, {}
        for env in case.findall("environment"):
            where = catalog
            if env.get("ref"):
                where, env = shared.get(env.get("ref"), (None, None))
                if env is None:
                    raise Skip("an unknown environment")
            self.setup(where, env)
        test = case.find("test")
        self.setup(catalog, test, is_test=True)
        self.template = self.mode = None
        for item in test:
            if item.tag == "initial-template":
                if len(item):
                    raise Skip("parameters of the first template")
                self.template = catalog.name(item, item.get("name"))
            elif item.tag == "initial-mode":
                if len(item) or item.get("select"):
                    raise Skip("a selection for the first mode")
                self.mode = item.get("name")
                if self.mode and not self.mode.startswith("#"):
                    self.mode = catalog.name(item, self.mode)
            elif item.tag == "initial-function":
                raise Skip("a first function")
        if self.main is None:
            raise Skip("no stylesheet")

    def need(self, need):
        value = need.get("value") or ""
        wanted = need.get("satisfied") != "false"
        text = f"{'' if wanted else 'no '}{need.tag} {value}"
        if need.tag == "spec":
            if bool(set(value.split()) & SPECS["xslt"]) != wanted:
                raise Other(text)
        elif need.tag == "feature":
            if value in ("schema_aware", "binary"):
                if wanted:
                    raise Skip(text)
            elif value == "HTML4":
                if wanted:
                    raise Other(text)
            elif value != "streaming" and not wanted:
                raise Other(text)
        elif need.tag in ("available_documents", "extension-function"):
            raise Skip(text)
        else:
            right = {
                "on-multiple-match": value == "recover",
                "default_html_version": value == "5",
                "package_version_resolution": value == "highest_version",
                "ignore_doc_failure": not wanted,
            }.get(need.tag, wanted)
            if not right:
                raise Other(text)

    def setup(self, catalog, env, is_test=False):
        from exi import dom, xpath

        folder = catalog.path.parent
        for item in env:
            path = folder / item.get("file", "")
            if item.tag in ("stylesheet", "package"):
                if item.get("role", "principal") == "principal":
                    self.main = path
                self.add_module(path)
            elif item.tag == "param":
                values = self.static if item.get("static") in ("yes", "true", "1") \
                    else self.params
                values[catalog.name(item, item.get("name"))] = xpath.evaluate(
                    item.get("select") or "()", None,
                    catalog.namespaces(item))
            elif item.tag == "resource":
                add_resource(self.documents, folder, item)
            elif item.tag == "source":
                if item.get("validation") not in (None, "skip", "strip"):
                    raise Skip("a source that is validated")
                if item.get("defines-stylesheet"):
                    raise Skip("a source that names its stylesheet")
                inline = item.find("content")
                data = read(path) if item.get("file") else (
                    content(item if inline is None else inline))
                base = url(path if item.get("file") else catalog.path)
                if item.get("uri"):
                    self.documents[urljoin(base, item.get("uri"))] = data
                if item.get("role") != ".":
                    continue
                try:
                    source = dom.parseString(data)
                except dom.DOMException as e:
                    raise Skip(f"source: {e}") from None
                source.documentURI = base
                documents_named(data, base, self.documents)
                if item.get("select"):
                    [source] = xpath.evaluate(
                        item.get("select"), source, catalog.namespaces(item))
                self.source = source
            elif item.tag in ("collection", "collation", "schema"):
                raise Skip(f"environment {item.tag}")

    def add_module(self, path):
        uri = url(path)
        if uri in self.modules or not path.is_file():
            return
        data = read(path)
        self.modules[uri] = data
        documents_named(data, uri, self.documents)
        try:
            root = ElementTree.fromstring(data)
        except ElementTree.ParseError:
            return
        for name in ("import", "include"):
            for item in root.iter(XSL + name):
                href = urljoin(uri, item.get("href", ""))
                if href.startswith("file:"):
                    self.add_module(Path(unquote(urlsplit(href).path)))

    def verdict(self):
        from exi import dom, xpath, xslt

        base = url(self.main)
        error = result = None
        modules = {}
        for uri, data in self.modules.items():
            # A broken module is an error only for a case that imports it.
            try:
                modules[uri] = dom.parseString(data)
            except dom.DOMException:
                if uri == base:
                    raise Skip("a stylesheet that is not XML 1.0") from None
        main = modules.pop(base)
        for uri in modules:
            self.documents.setdefault(uri, self.modules[uri])
        self.documents.setdefault(base, self.modules[base])
        try:
            sheet = xslt.Stylesheet(main, modules, base, self.static)
            result = sheet.transform(
                self.source, self.params, self.mode, self.template,
                self.documents)
        except xpath.XPathError as e:
            error = e
        checker = ResultChecker(self.catalog, error, result, base=base)
        [assertion] = self.case.find("result")
        checker.check(assertion)
        return "typed" if checker.typed else "pass"


# Running


def work(suite, path, skip):
    """Runs the cases of one set, and prints a line around each. A case
    that hangs or crashes ends the process, and the caller starts another
    for the rest."""
    resource.setrlimit(resource.RLIMIT_AS, (MEMORY, MEMORY))
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    import exi  # noqa: F401

    catalog = Catalog(path)
    shared = {}
    everywhere = Catalog(Path(SUITES[suite]) / "catalog.xml")
    for where in (everywhere, catalog):
        for env in where.root.findall("environment"):
            shared[env.get("name")] = where, env
    kind = SheetCase if suite == "xslt" else QueryCase
    for number, case in enumerate(catalog.root.iter("test-case")):
        if number < skip:
            continue
        print(json.dumps([case.get("name")]), flush=True)
        signal.setitimer(signal.ITIMER_REAL, SECONDS)
        try:
            verdict, reason = kind(suite, catalog, shared, case).verdict(), ""
        except Skip as e:
            verdict, reason = "skip", str(e)
        except Other as e:
            verdict, reason = "other", str(e)
        except Exception as e:
            named = "" if isinstance(e, Fail) else f"{type(e).__name__}: "
            verdict, reason = "fail", f"{named}{e}"
        signal.setitimer(signal.ITIMER_REAL, 0)
        print(json.dumps([case.get("name"), verdict, reason]), flush=True)


def run_set(suite, path):
    """(case, verdict, reason) for each case of a set."""
    results, code = [], None
    while code != 0:
        done = subprocess.run(
            [sys.executable, __file__, "--work", suite, str(path),
             str(len(results))],
            stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        code, running = done.returncode, None
        for line in done.stdout.decode("utf-8", "replace").splitlines():
            entry = json.loads(line)
            running = entry[0] if len(entry) == 1 else None
            if running is None:
                results.append(tuple(entry))
        if code != 0:
            if running is None:
                raise RuntimeError(
                    f"{path}: {done.stderr.decode('utf-8', 'replace')}")
            reason = "took too long" if code == -signal.SIGALRM \
                else f"the process ended with {code}"
            results.append((running, "fail", reason))
    return results


def run(suite, only=None, jobs=None):
    """{"set/case": (verdict, reason)} for a suite."""
    sets = [(n, p) for n, p in test_sets(suite) if only in (None, n)]
    jobs = jobs or max(1, (os.cpu_count() or 2) // 2)
    with ThreadPoolExecutor(jobs) as pool:
        found = pool.map(lambda s: run_set(suite, s[1]), sets)
        return {f"{name}/{case}": (verdict, reason)
                for (name, _), cases in zip(sets, found)
                for case, verdict, reason in cases}


def known(suite):
    path = KNOWN / f"{suite}.txt"
    return set(path.read_text("utf-8").split()) if path.exists() else set()


def revision(suite):
    command = ["git", "-C", str(SUITES[suite]), "rev-parse", "HEAD"]
    return subprocess.check_output(command, text=True).strip()


def compare(suite, results):
    """Failures that are not known, and known ones that are gone."""
    failed = {n for n, (verdict, _) in results.items() if verdict == "fail"}
    listed = known(suite) & results.keys()
    return sorted(failed - listed), sorted(listed - failed)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("suites", nargs="*", default=list(SUITES))
    parser.add_argument("--set", help="run one test set")
    parser.add_argument("--jobs", type=int)
    parser.add_argument("--update", action="store_true")
    parser.add_argument("--report", help="write each case and reason here")
    args = parser.parse_args()
    bad = False
    lines = []
    for suite in args.suites:
        results = run(suite, args.set, args.jobs)
        counts = collections.Counter(v for v, _ in results.values())
        ran = counts["pass"] + counts["typed"] + counts["fail"]
        share = 100 * (ran - counts["fail"]) / max(1, ran)
        print(f"{suite}: {share:.2f}% of {ran} pass;",
              ", ".join(f"{v} {n}" for v, n in sorted(counts.items())),
              flush=True)
        lines += [f"{suite}\t{name}\t{v}\t{' '.join(r.split())}\n"
                  for name, (v, r) in results.items()]
        new, gone = compare(suite, results)
        if args.update and not args.set:
            KNOWN.mkdir(exist_ok=True)
            names = [n for n, (v, _) in results.items() if v == "fail"]
            (KNOWN / f"{suite}.txt").write_text(
                "".join(f"{n}\n" for n in sorted(names)), "utf-8")
            continue
        for name in new:
            print(f"  new failure: {name}: {results[name][1]:.400}")
        for name in gone:
            print(f"  no longer fails: {name}")
        bad = bad or bool(new or gone)
    if args.report:
        Path(args.report).write_text("".join(lines), "utf-8")
    if args.update and not args.set:
        (KNOWN / "revisions.txt").write_text("".join(
            f"{suite} {revision(suite)}\n" for suite in SUITES), "utf-8")
    return bad


if __name__ == "__main__":
    if sys.argv[1:2] == ["--work"]:
        work(sys.argv[2], sys.argv[3], int(sys.argv[4]))
    else:
        sys.exit(main())
