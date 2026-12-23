"""Runs the examples in the docstrings and in README.md."""

import doctest
import re
from pathlib import Path

import pytest
from exi import dom, sax, xpath, xquery, xslt


def docstrings():
    for module in (dom, sax, xpath, xquery, xslt):
        yield module.__name__, module.__doc__
        for name, value in vars(module).items():
            if name.startswith("__") or isinstance(value, (int, str)):
                continue
            name = f"{module.__name__}.{name}"
            yield name, value.__doc__
            if isinstance(value, type):
                for key, member in vars(value).items():
                    if key != "__doc__" and not isinstance(member, (int, str)):
                        yield f"{name}.{key}", getattr(member, "__doc__", None)


EXAMPLES = [(name, doc) for name, doc in docstrings() if doc and ">>>" in doc]


@pytest.mark.parametrize("name, doc", EXAMPLES, ids=[n for n, _ in EXAMPLES])
def test_docstring(name, doc):
    test = doctest.DocTestParser().get_doctest(doc, {}, name, name, 0)
    out = []
    doctest.DocTestRunner().run(test, out=out.append)
    assert not out, "".join(out)


def test_readme():
    text = Path(__file__).parents[2].joinpath("README.md").read_text("utf-8")
    for code in re.findall(r"```python\n(.*?)```", text, re.S):
        exec(code, {})
