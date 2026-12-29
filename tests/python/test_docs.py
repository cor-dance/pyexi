"""Runs the examples in the docstrings and in README.md."""

import ast
import doctest
import re
from pathlib import Path

import pytest
import exi
from exi import dom, exi2, json, sax, xpath, xquery, xslt


PARSER = doctest.DocTestParser()


def docstrings():
    yield "exi", exi.__doc__
    for module in (dom, exi2, json, sax, xpath, xquery, xslt):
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


# These are here for programs written for xml.sax and xml.dom, and do
# nothing.
IGNORED = {
    "exi.dom.parse": {"parser", "bufsize"},
    "exi.dom.parseString": {"parser"},
    "exi.dom.getDOMImplementation": {"name", "features"},
    "exi.sax.make_parser": {"parser_list"},
    "exi.sax.prepare_input_source": {"base"},
    "exi.sax.IncrementalParser": {"bufsize"},
}


def options(doc):
    """The parameters with a default, and the place of each."""
    match = re.match(r"\w+(\(.*\))\n", doc)
    if not match:
        return {}
    args = ast.parse(f"lambda {match[1][1:-1]}: 0", mode="eval").body.args
    first = len(args.args) - len(args.defaults)
    return {arg.arg: i for i, arg in enumerate(args.args) if i >= first}


def test_every_option_is_used_in_an_example():
    unused = []
    for name, doc in DOCS:
        wanted = options(doc or "")
        for example in PARSER.get_examples(doc or ""):
            for call in ast.walk(ast.parse(example.source)):
                if not isinstance(call, ast.Call):
                    continue
                called = getattr(call.func, "attr", None)
                if called == name.rpartition(".")[2]:
                    given = {keyword.arg for keyword in call.keywords}
                    wanted = {option: i for option, i in wanted.items()
                              if option not in given and i >= len(call.args)}
        ignored = IGNORED.get(name, set())
        unused += [f"{name}({option}=)" for option in wanted
                   if option not in ignored]
    assert unused == []


OPERATORS = {
    "__len__": r"\blen\(",
    "__contains__": r"\bin\b",
    "__getitem__": r"\w\[",
    "__str__": r"\bstr\(",
    "__next__": r"\bfor\b.*\bin\b",
}


@pytest.mark.parametrize("module", [dom, exi2, json, sax, xpath, xquery, xslt])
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
