"""Refresh ui/translations/*/LC_MESSAGES/flclash-ui.po from the sources.

Collects the msgids Slint compiles (every @tr("...") in ui/*.slint), the
Chinese string literals in src/ (what Rust shows; formats become `{}`
templates that src/i18n.rs matches at display time) and the keys listed in
scripts/i18n-runtime.txt, minus scripts/i18n-ignore.txt (literals that are
data, not interface text). It keeps existing translations, fills new entries from
upstream's arb files where the Chinese text matches exactly, and leaves the
rest empty (shown in Chinese) for a translator.

    python scripts/i18n-extract.py [--report]
"""
import glob
import json
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LANGS = ['en', 'es', 'fr', 'ja', 'ko', 'ru']
TR = re.compile(r'@tr\(\s*"((?:[^"\\]|\\.)*)"')


def slint_unescape(s):
    out, i = [], 0
    while i < len(s):
        c = s[i]
        if c == '\\' and i + 1 < len(s):
            n = s[i + 1]
            out.append({'n': '\n', 't': '\t', 'r': '\r'}.get(n, n))
            i += 2
        else:
            out.append(c)
            i += 1
    return ''.join(out)


def po_escape(s):
    return s.replace('\\', '\\\\').replace('"', '\\"').replace('\n', '\\n').replace('\t', '\\t')


def po_unescape(s):
    out, i = [], 0
    while i < len(s):
        if s[i] == '\\' and i + 1 < len(s):
            n = s[i + 1]
            out.append({'n': '\n', 't': '\t', 'r': '\r'}.get(n, n))
            i += 2
        else:
            out.append(s[i])
            i += 1
    return ''.join(out)


def read_po(path):
    entries, comments = {}, {}
    if not os.path.exists(path):
        return entries, comments
    msgid = msgstr = None
    field = None
    pending = []
    for line in open(path, encoding='utf-8').read().splitlines() + ['']:
        line = line.strip()
        if not line:
            if msgid:
                entries[msgid] = msgstr or ''
                if pending:
                    comments[msgid] = pending
            msgid = msgstr = field = None
            pending = []
        elif line.startswith('#.'):
            pending.append(line)
        elif line.startswith('msgid '):
            msgid, field = po_unescape(line[7:-1]), 'id'
        elif line.startswith('msgstr '):
            msgstr, field = po_unescape(line[8:-1]), 'str'
        elif line.startswith('"'):
            if field == 'id':
                msgid += po_unescape(line[1:-1])
            elif field == 'str':
                msgstr += po_unescape(line[1:-1])
    return entries, comments


def collect():
    ids = {}
    for f in sorted(glob.glob(os.path.join(ROOT, 'ui', '*.slint'))):
        name = os.path.basename(f)
        for no, line in enumerate(open(f, encoding='utf-8'), 1):
            for m in TR.finditer(line):
                ids.setdefault(slint_unescape(m.group(1)), f'{name}:{no}')
    for f in sorted(glob.glob(os.path.join(ROOT, 'src', '**', '*.rs'), recursive=True)):
        name = os.path.relpath(f, os.path.join(ROOT, 'src')).replace('\\', '/')
        base = os.path.basename(f)
        if base.endswith('_tests.rs') or base in ('tests.rs', 'preview.rs'):
            continue
        src = open(f, encoding='utf-8').read().replace('\r\n', '\n')
        cut = re.search(r'#\[cfg\(test\)\]\s*mod tests', src)
        body = src[:cut.start()] if cut else src
        for offset, text in rust_literals(body):
            if CJK.search(text):
                ids.setdefault(rust_template(text), f'{name}:{body.count(chr(10), 0, offset) + 1}')
    for line in listed('i18n-runtime.txt'):
        ids.setdefault(line, 'runtime')
    for line in listed('i18n-ignore.txt'):
        if line.endswith('*'):
            for key in [k for k in ids if k.startswith(line[:-1])]:
                del ids[key]
        else:
            ids.pop(line, None)
    return ids


def listed(file):
    """One string per line: '#' starts a comment (\\# a string), \\n and \\0
    are escapes, and in i18n-ignore.txt a trailing * matches every string it
    begins."""
    for line in open(os.path.join(ROOT, 'scripts', file), encoding='utf-8'):
        line = line.rstrip('\n')
        if line and not line.startswith('#'):
            if line.startswith('\\#'):
                line = line[1:]
            yield line.replace('\\n', '\n').replace('\\0', '\0')


CJK = re.compile('[㐀-鿿]')
PLACEHOLDER = re.compile(r'\{\{|\}\}|\{[^{}]*\}')


def rust_template(text):
    """A format string's placeholders ({name}, {:?}, {0}) as `{}`."""
    return PLACEHOLDER.sub(lambda m: m.group(0) if m.group(0) in ('{{', '}}') else '{}', text)


def rust_literals(src):
    """(offset, value) of each string literal outside comments."""
    i, n = 0, len(src)
    escapes = {'n': '\n', 't': '\t', 'r': '\r', '0': '\0'}
    while i < n:
        c = src[i]
        if src.startswith('//', i):
            i = src.find('\n', i)
            if i < 0:
                return
            continue
        if src.startswith('/*', i):
            depth, i = 1, i + 2
            while i < n and depth:
                if src.startswith('/*', i):
                    depth, i = depth + 1, i + 2
                elif src.startswith('*/', i):
                    depth, i = depth - 1, i + 2
                else:
                    i += 1
            continue
        if c == "'":
            # A char literal ('"' included) or a lifetime.
            m = re.match(r"'(?:\\u\{[0-9a-fA-F]+\}|\\.|[^\\'])'", src[i:i + 12])
            i += m.end() if m else 1
            continue
        word_start = i == 0 or not (src[i - 1].isalnum() or src[i - 1] == '_')
        if c == 'r' and word_start:
            m = re.match(r'r(#*)"', src[i:i + 8])
            if m:
                close = '"' + m.group(1)
                end = src.find(close, i + m.end())
                yield i, src[i + m.end():end]
                i = end + len(close)
                continue
        if c == 'b' and word_start and src.startswith('b"', i):
            i += 1
            c = '"'
        if c == '"':
            j, out = i + 1, []
            while j < n and src[j] != '"':
                if src[j] != '\\':
                    out.append(src[j])
                    j += 1
                    continue
                e = src[j + 1]
                if e in escapes:
                    out.append(escapes[e])
                    j += 2
                elif e == 'u':
                    k = src.find('}', j)
                    out.append(chr(int(src[j + 3:k], 16)))
                    j = k + 1
                elif e == 'x':
                    out.append(chr(int(src[j + 2:j + 4], 16)))
                    j += 4
                elif e == '\n':
                    # A continued line drops the break and the next indent.
                    j += 2
                    while j < n and src[j] in ' \t\n':
                        j += 1
                else:
                    out.append(e)
                    j += 2
            yield i, ''.join(out)
            i = j + 1
            continue
        i += 1


def arb_pairs(lang):
    ref = os.path.join(ROOT, '.dev', 'flclash-reference', 'arb')
    zh = json.load(open(os.path.join(ref, 'intl_zh.arb'), encoding='utf-8'))
    try:
        other = json.load(open(os.path.join(ref, f'intl_{lang}.arb'), encoding='utf-8'))
    except FileNotFoundError:
        return {}
    pairs = {}
    for key, text in zh.items():
        if key.startswith('@') or not isinstance(text, str) or '{' in text:
            continue
        if isinstance(other.get(key), str):
            pairs.setdefault(text, other[key])
    return pairs


def arb_by_english(lang):
    """Upstream's text for an English translation that matches its intl_en
    value (the Chinese wording here differs from upstream's)."""
    ref = os.path.join(ROOT, '.dev', 'flclash-reference', 'arb')
    en = json.load(open(os.path.join(ref, 'intl_en.arb'), encoding='utf-8'))
    try:
        other = json.load(open(os.path.join(ref, f'intl_{lang}.arb'), encoding='utf-8'))
    except FileNotFoundError:
        return {}
    pairs = {}
    for key, text in en.items():
        if not key.startswith('@') and isinstance(text, str) and '{' not in text and isinstance(other.get(key), str):
            pairs.setdefault(text.strip().lower(), other[key])
    return pairs


def main():
    ids = collect()
    report = '--report' in sys.argv
    for lang in LANGS:
        path = os.path.join(ROOT, 'ui', 'translations', lang, 'LC_MESSAGES', 'flclash-ui.po')
        old, _ = read_po(path)
        arb = arb_pairs(lang)
        english = {} if lang == 'en' else read_po(os.path.join(ROOT, 'ui', 'translations', 'en', 'LC_MESSAGES', 'flclash-ui.po'))[0]
        by_english = {} if lang == 'en' else arb_by_english(lang)
        lines = ['msgid ""', 'msgstr ""', '"Content-Type: text/plain; charset=UTF-8\\n"',
                 f'"Language: {lang}\\n"', '"Plural-Forms: nplurals=2; plural=(n != 1);\\n"', '']
        missing = 0
        for msgid in sorted(ids, key=lambda k: (ids[k] == 'runtime', ids[k].split(':')[0].endswith('.rs'), ids[k].split(':')[0], int(ids[k].split(':')[1]) if ':' in ids[k] else 0)):
            text = old.get(msgid) or arb.get(msgid) or by_english.get(english.get(msgid, '').strip().lower(), '')
            if not text:
                missing += 1
                if report:
                    print(f'{ids[msgid]}\t{msgid!r}')
            lines.append(f'#. {ids[msgid]}')
            lines.append(f'msgid "{po_escape(msgid)}"')
            lines.append(f'msgstr "{po_escape(text)}"')
            lines.append('')
        os.makedirs(os.path.dirname(path), exist_ok=True)
        open(path, 'w', encoding='utf-8', newline='\n').write('\n'.join(lines))
        print(f'{lang}: {len(ids)} entries, {missing} untranslated')


main()
