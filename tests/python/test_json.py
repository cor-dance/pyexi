"""Tests for exi.json (W3C EXI for JSON / EXI4JSON)."""

import json as stdlib_json

import pytest
from exi import json


def test_constants():
    assert json.NS == "http://www.w3.org/2015/EXI/json"
    assert json.SCHEMA_ID == "exi4json"


@pytest.mark.parametrize(
    "text",
    [
        "{}",
        "[]",
        "null",
        "true",
        "false",
        '""',
        '"hello\\n\\t\\"world\\""',
        '"é中"',
        "[1,2,3]",
        "[9007199254740993,12345678901234567890,3.14159265358979323846]",
        '{"a":1,"b":[true,false,null,"x"]}',
        '{"map":1,"array":2,"string":3,"number":4,"boolean":5,"null":6,"other":7}',
        '{"":0,"a b":1,"a_b":2,"1key":3,"ns:k":4}',
    ],
)
def test_roundtrip_default(text):
    packet = json.to_exi(text)
    assert isinstance(packet, bytes)
    out = json.from_exi(packet)
    assert isinstance(out, str)
    assert out == text


def test_bytes_input():
    raw = '{"k":"v","n":123}'.encode("utf-8")
    assert json.from_exi(json.to_exi(raw)) == '{"k":"v","n":123}'


@pytest.mark.parametrize(
    "coding",
    ["bit-packed", "byte-aligned", "pre-compression", "compression"],
)
def test_codings_bare_and_with_options(coding):
    text = '{"items":[1,"two",true,null],"nested":{"x":42}}'

    bare = json.to_exi(text, coding=coding, header_options=False)
    assert json.from_exi(bare, coding=coding) == text

    with_opts = json.to_exi(text, coding=coding, header_options=True)
    assert json.from_exi(with_opts) == text


def test_coding_accepts_underscore():
    text = '{"a":1}'
    packet = json.to_exi(text, coding="byte_aligned")
    assert json.from_exi(packet, coding="byte_aligned") == text


def test_number_precision_preserved():
    big = "123456789012345678901234567890.123456789012345678901"
    out = json.from_exi(json.to_exi(f"[{big}]"))
    assert out == f"[{big}]"
    assert stdlib_json.loads(json.from_exi(json.to_exi('{"n":1.5}'))) == {
        "n": 1.5
    }


@pytest.mark.parametrize(
    "key, escaped",
    [
        ("", "_."),
        ("map", "_.map"),
        ("array", "_.array"),
        ("string", "_.string"),
        ("number", "_.number"),
        ("boolean", "_.boolean"),
        ("null", "_.null"),
        ("other", "_.other"),
        ("plain", "plain"),
        ("a number", "a_32.number"),
        ("1 key", "_49._32.key"),
        ("a_b", "a_95.b"),
    ],
)
def test_escape_unescape_key(key, escaped):
    assert json.escape_key(key) == escaped
    assert json.unescape_key(escaped) == key


def test_errors():
    with pytest.raises(json.JSONError):
        json.to_exi("{not valid json")
    with pytest.raises(json.JSONError):
        json.from_exi(b"")
    with pytest.raises(json.JSONError):
        json.unescape_key("bad_escape")
    with pytest.raises(json.JSONError) as exc:
        raise json.JSONError("boom")
    assert str(exc.value) == "boom"

    with pytest.raises(TypeError):
        json.to_exi(123)
    with pytest.raises(TypeError):
        json.from_exi('{"a":1}')
    with pytest.raises(ValueError):
        json.to_exi(b"\xff\xfe")
    with pytest.raises(ValueError):
        json.to_exi("{}", coding="unknown")
    with pytest.raises(ValueError):
        json.from_exi(b"\x80", coding="unknown")
