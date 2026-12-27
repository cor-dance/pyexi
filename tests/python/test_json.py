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


@pytest.mark.parametrize(
    "coding",
    ["bit-packed", "byte-aligned", "pre-compression", "compression"],
)
@pytest.mark.parametrize("header_options", [False, True])
@pytest.mark.parametrize("size", [1, 3, 3000])
def test_input_after_a_message_is_an_error(coding, header_options, size):
    # A second message used to be dropped without a word.
    text = "[" + ",".join(map(str, range(size))) + "]"
    message = json.to_exi(text, coding, header_options)
    given = None if header_options else coding
    assert json.from_exi(message, given) == text
    for rest in (message, b"\0", b"junk" * 3000):
        with pytest.raises(json.JSONError, match="input after the end"):
            json.from_exi(message + rest, given)


def test_truncated_input():
    text = '{"a":[1,"x",true]}'
    for coding in ("bit-packed", "byte-aligned", "compression"):
        message = json.to_exi(text, coding=coding)
        for end in range(len(message)):
            with pytest.raises(json.JSONError):
                json.from_exi(message[:end], coding=coding)


def test_input_in_another_coding():
    message = json.to_exi('{"a":[1,"x"]}')
    for coding in ("byte-aligned", "pre-compression", "compression"):
        with pytest.raises(json.JSONError):
            json.from_exi(message, coding=coding)
    # A header with options says what the coding is.
    message = json.to_exi("[1]", "compression", header_options=True)
    assert json.from_exi(message, coding="byte-aligned") == "[1]"


def test_surrogates():
    assert json.from_exi(json.to_exi('"\\ud83d\\ude00"')) == '"\U0001f600"'
    with pytest.raises(json.JSONError, match="surrogate"):
        json.to_exi('"\\ud800"')


def test_repeated_keys_are_kept():
    text = '{"a":1,"a":2}'
    assert json.from_exi(json.to_exi(text)) == text


def test_nesting():
    text = "[" * 100 + "]" * 100
    assert json.from_exi(json.to_exi(text)) == text
    for depth in (5_000, 100_000):
        with pytest.raises(json.JSONError, match="nesting"):
            json.to_exi("[" * depth + "]" * depth)
