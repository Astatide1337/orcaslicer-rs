"""Hex lines preserve NULs and invalid UTF-8 in all three inputs."""
import ast
import itertools
import random
import re
import sys
from pathlib import Path


def emit(*parts):
    print(*(p.hex() or "-" for p in parts))


def literal(s):
    return ast.literal_eval("b"+re.sub(r"(?<!\\)\\x([\da-fA-F])(?![\da-fA-F])", r"\\x0\1", s))


def tables(root):
    string = r'"(?:[^"\\]|\\.)*"'
    search = rf'TEST_REGEX_SEARCH\(\s*({string}),\s*(?:perl|normal),\s*({string}),\s*match_default,'
    replace = rf'TEST_REGEX_REPLACE\(\s*({string}),\s*(?:perl|normal),\s*({string}),\s*match_default(?:\|format_no_copy)?,\s*({string}),'
    invalid = rf'TEST_INVALID_REGEX\(\s*({string}),\s*(?:perl|normal)\s*\)'
    for path in sorted(Path(root).glob("*.cpp")):
        text = path.read_text(errors="replace")
        for p, s in re.findall(search, text):
            emit(literal(p), literal(s), b"<$&>")
        # Replay the same format strings with Orca's default copy flags.
        for p, s, f in re.findall(replace, text):
            emit(literal(p), literal(s), literal(f))
        for p in re.findall(invalid, text):
            emit(literal(p), b"", b"")


def generate(seed, count):
    rng = random.Random(seed)
    pick = rng.choice
    atoms = rb'a b . [a-b] [^x] [[:digit:]] \d \s \w \W \x61 (a) (a|b) (?:ab) (?i:a) (?>ab|a) (?<x>b)'.split()
    repeats = b"_ _ _ ? * + ?? *? +? ++ *+ {1,3} {2}".split()
    special = rb'^ $ \A \z \Z \b \B \G (?=a) (?!a) (?<=b) (?<!b) \K'.split()
    broken = rb'( [ [a [z-a] [[:bad:]] ) (?q) \xg \9 a** a{3,2}'.split() + [bytes([92])]
    formats = [b"", b"x", b"$&", b"<$1>-$2", b"$+", b"$^N", b"$+{x}", b"$`|$'", rb"\U$&\E", rb"\1\x41", b"$$", b""]
    for _ in range(count):
        def piece():
            return pick(atoms) + pick(repeats).strip(b"_")
        pattern = piece()
        kind = rng.randrange(8)
        if kind < 2:
            pattern = pick([b"", b"abc", b"ab" * 8]) + pick(broken)
        elif kind == 2:
            pattern += b"|" + piece()
        elif kind == 3:
            pattern = pick(special) + pattern
        elif kind == 4:
            pattern += pick(special)
        elif kind == 5:
            pattern += piece()
        elif kind == 6:
            pattern = pick([rb"(a)\1", rb"(?<x>a)\k<x>", rb"(a)?(?(1)b|a)", rb"\Q.[\E", rb"(?x)a #x", rb"a(*SKIP)(*F)|b", rb"a(?R)?b", b"", b"\x00", b"\xff"])
        subject = bytes(rng.choices(b"aabbaabx1 \t\r\n\0\x80\xc3\xa9\xff", k=rng.randrange(12)))
        emit(pattern, subject, pick(formats) + pick([b"", b"!", b"\x00\xff"]))


def byte_grid():
    patterns = [
        bytes([92, c]) for c in b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"
    ] + [
        b'^',
        b'$',
        b'.',
        b'(?-s:.)',
        b'(?-m:$)',
        b'[[:ascii:]]',
        b'[[:unicode:]]',
        b'[[:blank:]]',
        b'[[:word:]]',
        b'[[:space:]]',
        b'[\\b]',
        b'[\\B]',
        b'\\A.*\\Z',
        b'(?i)[A-Z]',
        b'\\p{lower}',
        b'\\p{L}',
        b'\\xFF',
        b'\\x{ff}',
        b'\\0377',
        b'(?i)\\l',
        b'a\\Kb',
        b'(?i:a)',
        b'(?i:a)(?-i:b)',
        b'(?<x>a)(b)',
        b'(a(b))',
        b'(a)?b',
        b'(?<x>a)|(?<x>b)',
        b'(?=a)\\K',
        b'\\Qabc',
        b'(?<a>a)(?(<a>)b|c)',
        b'\\g{1}',
        b'(?<x>a)\\g{x}',
        b'\\N{ae}',
        b'a(*ACCEPT)b',
        b'(?|a(b)|b(a))',
        b'a*?+',
        b'\\R+',
        b'\\X+',
        b'(?x:a b)',
        b'\\d+',
        b'(?-m:^)',
    ]
    formats = [
        b'$^N:$+:$1:$2:$&:$+{x}',
        b'${^N}:${^MATCH}:$LAST_SUBMATCH_RESULT:$MATCH:$PREMATCH:$POSTMATCH',
        b'\\0\\1\\2\\x41\\x{42}\\l$&\\U$&\\E',
        b'$00:$01:$0:$10:${1}2:$$',
    ]
    subjects = [
        b'',
        b'ab',
        b'aab',
        b'abc',
        b'AB',
        b'09',
        b' \t',
        b'\x0b\x0c',
        b'\x85\xa0',
        b'a\r\nb',
        b'a\n',
        b'\x00\xff',
        b'\x80\xc3\xa9',
        b'\r\n\r\n',
        b'\n\n',
        bytes(range(256)),
    ]
    for case in itertools.product(patterns, subjects, formats):
        emit(*case)


def recursion():
    patterns = (b"a(?R)?b", b"a(?R){0,2}b", b"a(?R)*b", b"a(?R)??b",
                b"a(?:(?R))?b", b"a(?R)?b(?R)?c", b"a(?R)?b|c", b"(a(?1)?b)", b"a(?R)?b?")
    for pattern in patterns:
        for n in range(11):
            for chars in itertools.product(b"ab", repeat=n):
                emit(pattern, bytes(chars), b"<$&>")


def boundaries():
    for p in (b"(a+)+$", b"(a|aa)+$", b"(a*)*b", b"(a?)*b", b"(a|a)*b", b"(.*)*Z"):
        for n in (8, 10, 12, 14, 15, 16, 17, 18, 19, 20, 22, 24, 26, 28, 30, 32):
            emit(p, b"a"*n+b"x", b"")
    for n in (79, 80, 81, 200, 399, 400, 401):
        for prefix in (b"(", b"(?>", b"(?="):
            emit(prefix*n+b"a"+b")"*n, b"a", b"")


def noise():
    rng = random.Random(1337)
    for _ in range(30000):
        emit(bytes(rng.choices(b'ab()?+*|[]{}\\^$.:,=-!0123gixd', k=rng.randint(1, 9))), b'a\nb', b'abc')


if sys.argv[1] == "bytes":
    byte_grid()
elif sys.argv[1] == "boundaries":
    boundaries()
elif sys.argv[1] == "recursion":
    recursion()
elif sys.argv[1] == "noise":
    noise()
elif sys.argv[1] == "tables":
    tables(sys.argv[2])
else:
    generate(int(sys.argv[1]), int(sys.argv[2]))
