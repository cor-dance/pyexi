"""The QT4CG suites for XPath, XQuery and XSLT, one test for each set.

    python -m pytest tests/qt4
    python -m pytest tests/qt4 -k "xpath and fn-abs"

run.py says where the suites come from and what known/*.txt is for. Without
the suites these tests are skipped, unless EXI_REQUIRE_QT4=1. Use
pytest-xdist (-n 4) to run them in parallel.
"""

import os
from pathlib import Path

import pytest

import run

SETS = []
for _suite, _root in run.SUITES.items():
    if Path(_root, "catalog.xml").exists():
        SETS += [pytest.param(_suite, name, path, id=f"{_suite}-{name}")
                 for name, path in run.test_sets(_suite)]
    else:
        SETS.append(pytest.param(_suite, None, None, id=_suite))


@pytest.mark.parametrize("suite, name, path", SETS)
def test_set(suite, name, path):
    if path is None:
        reason = f"no {suite} suite in {run.SUITES[suite]}"
        if os.environ.get("EXI_REQUIRE_QT4") == "1":
            pytest.fail(reason)
        pytest.skip(reason)
    results = {f"{name}/{case}": (verdict, reason)
               for case, verdict, reason in run.run_set(suite, path)}
    new, gone = run.compare(suite, results)
    lines = [f"{case}: {results[case][1]:.400}" for case in new]
    lines += [f"{case}: no longer fails, so remove it from known/{suite}.txt"
              for case in gone]
    assert not lines, "\n".join(lines)
    if all(v in ("skip", "other") for v, _ in results.values()):
        pytest.skip("no case applies")
