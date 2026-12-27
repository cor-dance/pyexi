"""Runs the examples in the docstrings and in README.md."""

import doctest
import re
from pathlib import Path

import pytest
from exi import dom, json, sax, xpath, xquery, xslt


PARSER = doctest.DocTestParser()


def docstrings():
    for module in (dom, json, sax, xpath, xquery, xslt):
        yield module.__name__, module.__doc__
        for name, value in vars(module).items():
            if name.startswith("__") or isinstance(value, (int, str)):
                continue
            name = f"{module.__name__}.{name}"
            yield name, value.__doc__
            if isinstance(value, type):
                for key, member in vars(value).items():
                    # Python writes the docstrings of the __slots__.
                    if key.startswith("__") or isinstance(member, (int, str)):
                        continue
                    if member is not None:
                        yield f"{name}.{key}", getattr(member, "__doc__", None)


DOCS = list(docstrings())
EXAMPLES = [(name, doc) for name, doc in DOCS if doc and ">>>" in doc]


def test_every_item_has_an_example():
    assert [name for name, doc in DOCS if ">>>" not in (doc or "")] == []


def test_every_function_is_used_in_its_example():
    unused = []
    for name, doc in DOCS:
        name, _, last = name.rpartition(".")
        code = "".join(e.source for e in PARSER.get_examples(doc or ""))
        # Classes such as Element come from methods, not from their names.
        is_class = last[:1].isupper()
        if not is_class and not re.search(rf"\b{last}\b", code):
            unused.append(f"{name}.{last}")
    assert unused == []


OPERATORS = {
    "__len__": r"\blen\(",
    "__contains__": r"\bin\b",
    "__getitem__": r"\w\[",
    "__str__": r"\bstr\(",
}


@pytest.mark.parametrize("module", [dom, json, sax, xpath, xquery, xslt])
def test_operators_are_used_in_the_class_examples(module):
    unused = []
    for name, value in vars(module).items():
        # An exception has str() from Python.
        if isinstance(value, type) and not issubclass(value, Exception):
            examples = PARSER.get_examples(value.__doc__ or "")
            code = "".join(e.source for e in examples)
            for slot, pattern in OPERATORS.items():
                if slot in vars(value) and not re.search(pattern, code):
                    unused.append(f"{name}.{slot}")
    assert unused == []


@pytest.mark.parametrize("name, doc", EXAMPLES, ids=[n for n, _ in EXAMPLES])
def test_docstring(name, doc):
    test = PARSER.get_doctest(doc, {}, name, name, 0)
    out = []
    doctest.DocTestRunner().run(test, out=out.append)
    assert not out, "".join(out)


def test_readme():
    text = Path(__file__).parents[2].joinpath("README.md").read_text("utf-8")
    for code in re.findall(r"```python\n(.*?)```", text, re.S):
        exec(code, {})
