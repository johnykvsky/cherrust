#!/usr/bin/env python3
"""Convert a CherryTree SQLite document (.ctb) to a cherrust document (.crb).

Needs only Python 3.8+ built with SQLite 3.37+. The .ctb file is only read.

Rich text loses its formatting. Code boxes become fenced blocks and tables
become markdown tables. Images and attached files are NOT carried over; each
leaves a "[removed ...]" line, so keep the original if you need them.
"""

import argparse
import os
import sqlite3
import sys
import tempfile
import xml.etree.ElementTree as ET
from collections import Counter
from pathlib import Path

# Must match cherrust/src/core/doc.rs.
APPLICATION_ID = 0x43524231
VERSION = 1
SCHEMA = """
CREATE TABLE node (
  id        INTEGER PRIMARY KEY,
  parent_id INTEGER REFERENCES node(id) ON DELETE CASCADE,
  position  INTEGER NOT NULL,
  name      TEXT    NOT NULL,
  type      TEXT    NOT NULL CHECK (type IN ('text','markdown','json')),
  tags      TEXT    NOT NULL DEFAULT '',
  read_only INTEGER NOT NULL DEFAULT 0 CHECK (read_only IN (0,1)),
  created   INTEGER NOT NULL,
  modified  INTEGER NOT NULL,
  deleted   INTEGER
) STRICT;
CREATE TABLE body (
  node_id INTEGER PRIMARY KEY REFERENCES node(id) ON DELETE CASCADE,
  text    TEXT NOT NULL
) STRICT;
"""

RICH = "custom-colors"
PLAIN = "plain-text"


def columns(db, table):
    return {row[1] for row in db.execute(f"PRAGMA table_info({table})")}


def integer(value):
    """CherryTree columns are loosely typed: old versions wrote REAL timestamps."""
    try:
        return int(value or 0)
    except (ValueError, OverflowError):
        try:
            return int(float(value))
        except (ValueError, OverflowError):
            return 0


def string(value):
    if isinstance(value, bytes):
        return value.decode("utf-8", "replace")
    return "" if value is None else str(value)


def rows(db, table, wanted, node_id):
    """Rows of an embedded object table, which a document may not have."""
    if not columns(db, table):
        return []
    return db.execute(f"SELECT {wanted} FROM {table} WHERE node_id=?", (node_id,)).fetchall()


def rich_text(xml):
    parts = []
    for element in ET.fromstring(xml.encode("utf-8")).findall("rich_text"):
        text = element.text or ""
        parts.append(text)
        # Keep web link targets that the visible text does not show.
        kind, _, target = element.get("link", "").partition(" ")
        if kind == "webs" and target and target != text:
            parts.append(f" <{target}>")
    return "".join(parts)


def markdown_table(xml):
    table = [
        [(cell.text or "").replace("|", "\\|").replace("\n", " ") for cell in row.findall("cell")]
        for row in ET.fromstring(xml.encode("utf-8")).findall("row")
    ]
    if not table:
        return ""
    header = table.pop()  # CherryTree stores the header row last.
    lines = [header, ["---"] * len(header), *table]
    return "\n".join("| " + " | ".join(line) + " |" for line in lines)


def embedded_objects(db, node_id, report):
    """(character offset, replacement text, is a block) for each object."""
    found = []
    for offset, text, syntax in rows(db, "codebox", "offset, txt, syntax", node_id):
        offset, text = integer(offset), string(text)
        fence = "~~~~" if "```" in text else "```"
        language = "" if syntax in (None, PLAIN) else syntax
        found.append((offset, f"{fence}{language}\n{text}\n{fence}", True))
        report["code boxes turned into fenced blocks"] += 1
    for offset, xml in rows(db, "grid", "offset, txt", node_id):
        offset, xml = integer(offset), string(xml)
        try:
            text = markdown_table(xml)
        except ET.ParseError:
            text = xml
            report["unreadable tables kept as XML"] += 1
        found.append((offset, text, True))
        report["tables turned into markdown"] += 1
    for offset, anchor, filename, data in rows(db, "image", "offset, anchor, filename, png", node_id):
        offset = integer(offset)
        if anchor:
            found.append((offset, "", False))
        elif filename == "__ct_special.tex":
            found.append((offset, bytes(data or b"").decode("utf-8", "replace"), True))
            report["equations kept as LaTeX source"] += 1
        elif filename:
            found.append((offset, f"[removed file: {filename}]", False))
            report["ATTACHED FILES REMOVED"] += 1
        else:
            found.append((offset, "[removed image]", False))
            report["IMAGES REMOVED"] += 1
    return sorted(found, key=lambda item: item[0])


def merge(text, objects):
    """Insert objects. In offsets, each earlier object counts as one character."""
    out = ""
    used = 0
    for count, (offset, replacement, block) in enumerate(objects):
        end = max(used, offset - count)
        out += text[used:end]
        used = end
        if block and out and not out.endswith("\n"):
            out += "\n"
        out += replacement
        if block and used < len(text) and text[used] != "\n":
            out += "\n"
    return out + text[used:]


def read_content(db, node_id, has_times, report):
    """The properties and text of one CherryTree node, in cherrust terms."""
    times = "ts_creation, ts_lastsave" if has_times else "0, 0"
    row = db.execute(
        f"SELECT name, txt, syntax, tags, is_ro, is_richtxt, {times} FROM node WHERE node_id=?",
        (node_id,),
    ).fetchone()
    if row is None:
        return None
    name, text, syntax, tags, is_ro, is_rich, created, modified = row
    text, syntax, tags = string(text), string(syntax) or PLAIN, string(tags)
    is_ro, is_rich = integer(is_ro), integer(is_rich)
    kind = "text"
    if syntax == RICH or is_rich & 1:
        try:
            objects = embedded_objects(db, node_id, report)
            plain = rich_text(text) if text else ""
            # Fences and tables are markdown.
            if any(block for _, _, block in objects):
                kind = "markdown"
            text = merge(plain, objects)
            report["rich text nodes made plain"] += 1
        except ET.ParseError:
            report["unreadable nodes kept as raw XML"] += 1
    elif syntax in ("markdown", "json"):
        kind = syntax
    elif syntax != PLAIN:
        # A code node: remember the language as a tag.
        tags = f"{tags} {syntax}".strip()
        report["code nodes made text, language kept as a tag"] += 1
    return (string(name), kind, tags, is_ro & 1, integer(created), integer(modified)), text


def convert(source, target):
    report = Counter()
    old = sqlite3.connect(source.resolve().as_uri() + "?mode=ro", uri=True)
    old.text_factory = lambda raw: raw.decode("utf-8", "replace")
    node_columns, child_columns = columns(old, "node"), columns(old, "children")
    if not node_columns or not child_columns:
        raise ValueError("not a CherryTree SQLite document")
    has_times = {"ts_creation", "ts_lastsave"} <= node_columns
    master = "master_id" if "master_id" in child_columns else "0"

    children = {}
    for node_id, parent, master_id in old.execute(
        f"SELECT node_id, father_id, {master} FROM children ORDER BY father_id, sequence, node_id"
    ):
        children.setdefault(integer(parent), []).append((integer(node_id), integer(master_id)))

    new = sqlite3.connect(target)
    new.executescript(SCHEMA)
    new.execute(f"PRAGMA application_id={APPLICATION_ID}")
    new.execute(f"PRAGMA user_version={VERSION}")
    queue = [(0, None)]  # (CherryTree id, cherrust id)
    seen = set()
    next_id = 1
    with new:
        while queue:
            old_parent, new_parent = queue.pop()
            position = 0
            for node_id, master_id in children.get(old_parent, []):
                if node_id in seen:
                    continue
                seen.add(node_id)
                content = read_content(old, master_id if master_id > 0 else node_id, has_times, report)
                if content is None:
                    report["entries without content skipped"] += 1
                    continue
                if master_id > 0:
                    report["shared nodes turned into independent copies"] += 1
                props, text = content
                name, kind, tags, read_only, created, modified = props
                new.execute(
                    "INSERT INTO node VALUES (?,?,?,?,?,?,?,?,?,NULL)",
                    (next_id, new_parent, position, name, kind, tags, read_only, created, modified),
                )
                new.execute("INSERT INTO body VALUES (?,?)", (next_id, text))
                queue.append((node_id, next_id))
                next_id += 1
                position += 1
    old.close()
    new.close()
    return next_id - 1, report


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("source", type=Path, help="CherryTree .ctb file")
    parser.add_argument("target", type=Path, nargs="?", help="output file, default: source with .crb")
    parser.add_argument("-f", "--force", action="store_true", help="replace an existing output file")
    args = parser.parse_args()
    source = args.source
    target = args.target or source.with_suffix(".crb")

    if not source.is_file():
        parser.error(f"{source}: no such file")
    if target.exists():
        if os.path.samefile(source, target):
            parser.error("the output must be a different file")
        if not args.force:
            parser.error(f"{target} exists, use --force to replace it")

    temporary = None
    try:
        # A name that nothing uses yet, and readable by the owner only.
        handle, name = tempfile.mkstemp(dir=target.parent, prefix=target.name + ".", suffix=".tmp")
        os.close(handle)
        temporary = Path(name)
        count, report = convert(source, temporary)
        os.chmod(temporary, source.stat().st_mode & 0o777 | 0o600)
        os.replace(temporary, target)
    except (sqlite3.Error, OSError, ValueError) as error:
        if temporary and temporary.exists():
            temporary.unlink()
        sys.exit(f"{source}: {error}")

    print(f"{target}: {count} nodes")
    for what, number in sorted(report.items()):
        print(f"  {what}: {number}")


if __name__ == "__main__":
    main()
