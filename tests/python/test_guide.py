"""The examples in docs/guide.md run as written."""

import doctest
from pathlib import Path
import re

GUIDE = Path(__file__).parents[2] / "docs" / "guide.md"


def test_guide():
    text = GUIDE.read_text("utf-8")
    # Blank lines keep the line numbers of the file in the report.
    lines, inside = [], False
    for line in text.splitlines():
        if re.match("```", line):
            inside = line == "```pycon"
            line = ""
        lines.append(line if inside else "")
    test = doctest.DocTestParser().get_doctest(
        "\n".join(lines) + "\n", {}, GUIDE.name, str(GUIDE), 0)
    runner = doctest.DocTestRunner(verbose=False)
    runner.run(test)
    assert test.examples and not runner.failures
