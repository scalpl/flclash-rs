"""Refresh ui/translations/*/LC_MESSAGES/flclash-ui.po from the sources.

Collects the msgids Slint compiles (every @tr("...") in ui/*.slint) and the
ones looked up at run time (scripts/i18n-runtime.txt: keys passed to I18n.t
and src/i18n.rs), keeps existing translations, fills new entries from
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
LANGS = ['en']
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
    runtime = os.path.join(ROOT, 'scripts', 'i18n-runtime.txt')
    for line in open(runtime, encoding='utf-8'):
        line = line.rstrip('\n')
        if line and not line.startswith('#'):
            ids.setdefault(line.replace('\\n', '\n'), 'runtime')
    return ids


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


def main():
    ids = collect()
    report = '--report' in sys.argv
    for lang in LANGS:
        path = os.path.join(ROOT, 'ui', 'translations', lang, 'LC_MESSAGES', 'flclash-ui.po')
        old, _ = read_po(path)
        arb = arb_pairs(lang)
        lines = ['msgid ""', 'msgstr ""', '"Content-Type: text/plain; charset=UTF-8\\n"',
                 f'"Language: {lang}\\n"', '"Plural-Forms: nplurals=2; plural=(n != 1);\\n"', '']
        missing = 0
        for msgid in sorted(ids, key=lambda k: (ids[k] == 'runtime', ids[k].split(':')[0], int(ids[k].split(':')[1]) if ':' in ids[k] else 0)):
            text = old.get(msgid) or arb.get(msgid, '')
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
