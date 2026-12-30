"""Flutto translation checks for local use and CI. Requires only Python 3.10+."""
import collections
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
APP = ROOT / "crates/app"
LANGS = set("en ja zh-TW zh-CN de es pt-BR ru fr ko th vi it pl uk".split())
IDS = {lang.lower().replace("-", "") for lang in LANGS}
ERRORS = []


def check(ok, message):
    if not ok:
        ERRORS.append(message)


def scalar(raw):
    # The project uses one line per translation. Cargo validates the YAML itself.
    if raw.startswith('"'):
        try:
            return json.loads(raw)
        except ValueError:
            pass
    if raw.startswith("'") and raw.endswith("'"):
        return raw[1:-1].replace("''", "'")
    return raw


def validate(key, row, expected, installer=False):
    check(set(row) == expected, f"{key}: languages differ: {sorted(set(row) ^ expected)}")
    english = row.get("en", "")
    pattern = r"\[name\]|flutto-setup\.exe|%[a-zA-Z0-9]+" if installer else r"%\{[^}]+\}|#[pn]"
    args = sorted(re.findall(pattern, english))
    for lang, text in row.items():
        label = f"{key}/{lang}"
        check(key == "confirm.gap" or text.strip(), f"{label}: empty")
        if not key.endswith(("_one", "_one_trash")):
            check(sorted(re.findall(pattern, text)) == args, f"{label}: substitutions differ")
        if lang != "en" and text == english and re.search("[a-zA-Z]{2}", re.sub(pattern, "", english)):
            check(not installer and lang in SHARED.get(english, ()), f"{label}: identical to English")


def catalog():
    result = {}
    for path in sorted((APP / "locales").glob("*.yml")):
        key = None
        for i, line in enumerate(path.read_text("utf-8-sig").splitlines(), 1):
            if not line.strip() or line.lstrip().startswith(("#", "_version:")):
                continue
            head = re.fullmatch(r"([\w.-]+):\s*(?:#.*)?", line)
            if head:
                key = head[1]
                check(key not in result, f"{path.name}:{i}: duplicate {key}")
                result[key] = {}
                continue
            item = re.fullmatch(r"  ([\w-]+):\s*(.*)", line)
            if item and key:
                check(item[1] not in result[key], f"{key}: duplicate {item[1]}")
                result[key][item[1]] = scalar(item[2].strip())
            else:
                ERRORS.append(f"{path.name}:{i}: expected one translation per line")
    for key, row in result.items():
        # Preserve upstream Slovak and Czech for future merges. The Flutto helper ships 15 locales.
        validate(key, {k:v for k,v in row.items() if k not in {"sk","cs"}}, LANGS)
    return result


def installer():
    section = ""
    messages = collections.defaultdict(dict)
    ids = set()
    folder = ROOT / "installer"
    source = (folder / "arke.iss").read_text("utf-8-sig")
    for line in source.splitlines():
        if line.startswith("["):
            section = line
        elif not line.strip() or line.startswith((";", "#")):
            continue
        elif section == "[Languages]":
            match = re.match(r'Name: "(\w+)"; MessagesFile: "([^"]+)"', line)
            if not match:
                ERRORS.append(f"bad installer language: {line}")
                continue
            lang, path = match.groups()
            check(lang not in ids, f"duplicate installer language {lang}")
            ids.add(lang)
            if not path.startswith("compiler:"):
                check((folder / path.replace("\\", "/")).is_file(), f"{path}: missing language file")
        elif section in ("[Messages]", "[CustomMessages]"):
            entry = re.fullmatch(r"(\w+)\.(\w+)=(.*)", line)
            if not entry:
                ERRORS.append(f"expected localized installer message: {line}")
                continue
            lang, key, value = entry.groups()
            check(lang not in messages[key], f"{key}: duplicate {lang}")
            messages[key][lang] = value
        elif section == "[Code]" and re.search(r"(?:MsgBox|RaiseException)\(\s*'", line):
            ERRORS.append("Use CustomMessage instead of literal installer text")
    check(ids == IDS, f"installer languages differ: {ids ^ IDS}")
    for key in {"SelectTasksLabel2", "WindowsVersionNotSupported", "KeepSettings"} | set(re.findall(r"CustomMessage\('(\w+)'\)", source)):
        check(key in messages, f"installer message missing: {key}")
    for key, row in messages.items():
        validate(key, row, IDS, True)
    return len(messages)


def sources(keys):
    src = APP / "src"
    buttons = (src / "plugins/picker/windows-buttons.tsv").read_text("utf-8").splitlines()
    verbs = {}
    check(len(buttons) == len(LANGS), "Windows picker needs one row per language")
    check({line.split("\t")[0] for line in buttons} == LANGS, "Windows picker languages differ")
    for row in buttons:
        cells = row.split("\t")
        check(len(cells) >= 3 and all(cells), f"Missing picker verb: {row}")
        for i, verb in enumerate(cells[1:]):
            check(verbs.setdefault(verb, i > 0) == (i > 0), f"Ambiguous picker action: {verb}")
    for path in src.rglob("*"):
        if path.suffix not in {".cs", ".rs"} or "tests" in path.parts:
            continue
        code = path.read_text("utf-8-sig")
        for key in re.findall(r'(?:\bT|\bt!)\(\s*"([\w.-]+)"', code):
            check(key in keys, f"{path.name}: unknown key {key}")
        if path.suffix == ".cs":
            for key in re.findall(r'\bT\("([^"]+)"', code):
                check(key == "plugins.profiles" or key.startswith("profile."), f"not embedded: {key}")
        # Check visible labels, not e.g. native dialog recognition or test paths.
        for match in re.finditer(r'(?:(?:\.child|\.label|\.tooltip|\.title|Warn|Ask|MessageBox\.Show|Window)\(|(?:LabelAt|Btn)\(\s*[\w.]+,|Button::new\(\s*"[\w-]+",)\s*"([^"\n]+)"', code):
            value = match[1]
            if value not in ("Windows Hello", "Flutto", "Flutto  |  ", "Win+E", "PIN") and re.search(r"[^\W\d_]{2}", value):
                ERRORS.append(f"{path.name}: localize label {value!r}")

# Reviewed shared spellings, units, product names and plural forms.
SHARED = {
    'Normal': ['de', 'es', 'pt-BR'],
    'Similar': ['es', 'pt-BR'],
    'PC (local)': ['es', 'pt-BR', 'fr'],
    'Description': ['fr'],
    'Version': ['de', 'fr'],
    'Tags': ['de'],
    'tag': ['de'],
    'Tags: %{tags}': ['de'],
    'Orange': ['de', 'fr'],
    '“%{tag}”: %{count} item': ['pt-BR'],
    'Globe': ['fr'],
    'Terminal': 'de es pt-BR fr vi pl'.split(),
    'Link': ['de', 'pt-BR'],
    "Menu": "pt-BR fr vi it pl".split(),
    "Flutto Labs": LANGS,
    'OK': 'ja de pt-BR fr it pl'.split(),
    '%{app} (PID %{pid})': 'de es fr it ja pl pt-BR ru th uk vi'.split(),
    '%{bytes} bytes': 'es pt-BR'.split(),
    '%{count} file': 'it'.split(),
    '%{count} folder': 'pl'.split(),
    '%{count} item': 'pt-BR'.split(),
    '%{count} pages': 'fr'.split(),
    '%{count} slides': 'pt-BR'.split(),
    '%{h} h %{m} min': 'de es fr it pt-BR'.split(),
    '%{m} min': 'de es fr it pl pt-BR'.split(),
    '%{m} min %{s} s': 'de es fr it pl pt-BR'.split(),
    '%{px} px': 'de es fr it ja pl pt-BR ru th uk vi zh-CN zh-TW'.split(),
    '%{size} (%{bytes} bytes)': 'es pt-BR'.split(),
    '1 KB = 1000 bytes': 'es pt-BR'.split(),
    '1 file': 'it'.split(),
    '1 folder': 'pl'.split(),
    '1 item': 'pt-BR'.split(),
    '1 item, %{size}': 'pt-BR'.split(),
    '1 item/s': 'pt-BR'.split(),
    '1 page': 'fr'.split(),
    '1 slide': 'pt-BR'.split(),
    'Acrylic': 'pl th vi'.split(),
    'Apps': 'de'.split(),
    'Archives': 'fr'.split(),
    'Arke %{version}': 'de es fr it ja ko pl pt-BR ru th uk vi zh-CN zh-TW'.split(),
    'Arke File Explorer Aa 123': 'th vi'.split(),
    'Audio': 'de es fr it'.split(),
    'Code': 'de fr'.split(),
    'Color': 'es'.split(),
    'Desktop': 'de it'.split(),
    'Destination': 'fr'.split(),
    'Details': 'de'.split(),
    'Dimensions': 'fr'.split(),
    'Documents': 'fr'.split(),
    'Downloads': 'de pt-BR'.split(),
    'Extension': 'fr'.split(),
    'FTP': 'de es fr it ja ko pl pt-BR ru th uk vi zh-CN zh-TW'.split(),
    'File system': 'it'.split(),
    'Folder': 'pl'.split(),
    'General': 'es'.split(),
    'Graphite': 'fr'.split(),
    'Home': 'it'.split(),
    'Image': 'fr'.split(),
    'Images': 'fr'.split(),
    'Index': 'de fr'.split(),
    'Indigo': 'de fr'.split(),
    'Info': 'de it'.split(),
    'Integration': 'de'.split(),
    'Layout': 'de it pt-BR'.split(),
    'Mica': 'de es fr it ja ko pl pt-BR th uk vi zh-CN zh-TW'.split(),
    'Mica Alt': 'de es fr it ja ko pl pt-BR th uk vi zh-CN zh-TW'.split(),
    'Name': 'de'.split(),
    'Nightly': 'de es fr it ja ko pl pt-BR ru th uk vi zh-CN zh-TW'.split(),
    'Other': 'it pl uk'.split(),
    'Pages': 'fr'.split(),
    'Password': 'it'.split(),
    'Pause': 'de fr uk'.split(),
    'Permissions': 'fr'.split(),
    'Photos': 'fr'.split(),
    'Plugins': 'de pt-BR'.split(),
    'Port': 'de fr pl'.split(),
    'Quick Look': 'th'.split(),
    'RC': 'de es fr it ja ko pl pt-BR ru th uk vi zh-CN zh-TW'.split(),
    'Ratio': 'fr'.split(),
    'SFTP': 'de es fr it ja ko pl pt-BR ru th uk vi zh-CN zh-TW'.split(),
    'Scripts': 'es fr pt-BR'.split(),
    'Separator': 'pl'.split(),
    'Server': 'de it'.split(),
    'Slide %{n}': 'pt-BR'.split(),
    'Slides': 'pt-BR'.split(),
    'Stable': 'de fr ja ko ru'.split(),
    'Standard': 'de fr it'.split(),
    'Style': 'fr'.split(),
    'System': 'de'.split(),
    'Type': 'fr'.split(),
    'Update': 'de'.split(),
    'Updates': 'de'.split(),
    'Version %{version}': 'de fr'.split(),
    'Video': 'de it vi'.split(),
    'Videos': 'de'.split(),
    'WebDAV': 'de es fr it ja ko pl pt-BR ru th uk vi zh-CN zh-TW'.split(),
    'Windows': 'de es fr it ja ko pl pt-BR ru th uk vi zh-CN zh-TW'.split(),
    'Windows File Explorer': 'vi'.split(),
    '[image]': 'fr'.split(),
    'ext:pdf  size:>10mb  dm:today': 'de es fr ja ko pt-BR ru th'.split(),
}

if __name__ == "__main__":
    keys = catalog()
    sources(keys)
    count = installer()
    if ERRORS:
        raise SystemExit("\n".join(ERRORS))
    print(f"OK: {len(keys)} app keys, {count} installer messages, {len(LANGS)} languages")
