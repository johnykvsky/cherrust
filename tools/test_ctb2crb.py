#!/usr/bin/env python3
"""Tests of the converter: python3 tools/test_ctb2crb.py"""

import os
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import ctb2crb

HERE = Path(__file__).resolve().parent
RICH = "custom-colors"


def make_ctb(path, nodes, extra=""):
    """nodes: (id, parent, sequence, master, name, text, syntax, tags, read only, rich)"""
    db = sqlite3.connect(path)
    db.executescript(
        """
        CREATE TABLE node (node_id INTEGER, name TEXT, txt TEXT, syntax TEXT, tags TEXT,
          is_ro INTEGER, is_richtxt INTEGER, ts_creation INTEGER, ts_lastsave INTEGER);
        CREATE TABLE children (node_id INTEGER, father_id INTEGER, sequence INTEGER, master_id INTEGER);
        CREATE TABLE codebox (node_id INTEGER, offset INTEGER, txt TEXT, syntax TEXT);
        CREATE TABLE grid (node_id INTEGER, offset INTEGER, txt TEXT);
        CREATE TABLE image (node_id INTEGER, offset INTEGER, anchor TEXT, filename TEXT, png BLOB);
        """
    )
    for node, parent, sequence, master, name, text, syntax, tags, ro, rich in nodes:
        db.execute("INSERT INTO children VALUES (?,?,?,?)", (node, parent, sequence, master))
        if not master:
            db.execute(
                "INSERT INTO node VALUES (?,?,?,?,?,?,?,100,200.5)", (node, name, text, syntax, tags, ro, rich)
            )
    db.executescript(extra)
    db.commit()
    db.close()


class Convert(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.source = Path(folder.name) / "notes.ctb"
        self.target = Path(folder.name) / "notes.crb"

    def run_script(self, *arguments):
        command = [sys.executable, str(HERE / "ctb2crb.py"), str(self.source), *arguments]
        return subprocess.run(command, capture_output=True, text=True)

    def notes(self):
        db = sqlite3.connect(self.target)
        self.addCleanup(db.close)
        return db.execute(
            "SELECT n.name, p.name, n.position, n.type, n.tags, n.read_only, n.created, n.modified, text"
            " FROM node n JOIN body ON node_id = n.id LEFT JOIN node p ON p.id = n.parent_id ORDER BY n.id"
        ).fetchall()

    def test_tree_and_properties(self):
        make_ctb(
            self.source,
            [
                (1, 0, 2, 0, "second", "b", "plain-text", "", 0, 0),
                (2, 0, 1, 0, "first", "a", "markdown", "x y", 1, 0),
                (3, 2, 1, 0, "child", "print()", "python", "", 0, 0),
                (4, 1, 1, 2, "", "", "", "", 0, 0),
            ],
        )
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertCountEqual(
            self.notes(),
            [
                ("first", None, 0, "markdown", "x y", 1, 100, 200, "a"),
                ("second", None, 1, "text", "", 0, 100, 200, "b"),
                ("child", "first", 0, "text", "python", 0, 100, 200, "print()"),
                ("first", "second", 0, "markdown", "x y", 1, 100, 200, "a"),
            ],
        )
        db = sqlite3.connect(self.target)
        self.addCleanup(db.close)
        self.assertEqual(db.execute("PRAGMA application_id").fetchone()[0], ctb2crb.APPLICATION_ID)
        self.assertEqual(db.execute("PRAGMA foreign_key_check").fetchall(), [])

    def test_rich_text_and_objects(self):
        text = '<node><rich_text weight="heavy">ab</rich_text><rich_text link="webs http://x.y">cd</rich_text></node>'
        make_ctb(
            self.source,
            [(1, 0, 1, 0, "rich", text, RICH, "", 0, 1)],
            "INSERT INTO codebox VALUES (1, 1, 'code', 'sh'); INSERT INTO image VALUES (1, 3, '', '', x'00');",
        )
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("IMAGES REMOVED: 1", result.stdout)
        note = self.notes()[0]
        self.assertEqual(note[3], "markdown")
        self.assertEqual(note[8], "a\n```sh\ncode\n```\nb[removed image]cd <http://x.y>")

    def test_refuses_to_damage_files(self):
        self.source.write_text("not a database, but long enough to be looked at as one")
        self.assertNotEqual(self.run_script().returncode, 0)
        self.assertEqual(os.listdir(self.source.parent), ["notes.ctb"])
        self.source.unlink()
        make_ctb(self.source, [(1, 0, 1, 0, "a", "", "plain-text", "", 0, 0)])
        self.target.write_text("precious")
        self.assertNotEqual(self.run_script().returncode, 0)
        self.assertEqual(self.target.read_text(), "precious")
        self.assertEqual(self.run_script("--force").returncode, 0)

    def test_other_files_are_left_alone(self):
        make_ctb(self.source, [(1, 0, 0, 0, "a", "text", "plain-text", "", 0, 0)])
        mine = self.target.with_name("notes.crb.new")
        mine.write_text("my own file")
        self.assertEqual(self.run_script().returncode, 0)
        self.assertEqual(mine.read_text(), "my own file")
        self.assertEqual(len(list(self.target.parent.iterdir())), 3)

    def test_the_copy_is_as_private_as_the_original(self):
        make_ctb(self.source, [(1, 0, 1, 0, "a", "", "plain-text", "", 0, 0)])
        self.source.chmod(0o600)
        self.assertEqual(self.run_script().returncode, 0)
        self.assertEqual(self.target.stat().st_mode & 0o777, 0o600)


class Parts(unittest.TestCase):
    def test_table_header_comes_first(self):
        xml = "<table><row><cell>1|2</cell></row><row><cell>head</cell></row></table>"
        self.assertEqual(ctb2crb.markdown_table(xml), "| head |\n| --- |\n| 1\\|2 |")

    def test_loosely_typed_numbers(self):
        self.assertEqual([ctb2crb.integer(v) for v in (None, "7", "1.5", "x", 2.9)], [0, 7, 1, 0, 2])

    def test_schema_matches_the_app(self):
        rust = (HERE.parent / "src/core/doc.rs").read_text()
        self.assertIn(ctb2crb.SCHEMA.strip(), rust)

    def test_objects_count_as_one_character(self):
        self.assertEqual(ctb2crb.merge("abc", [(1, "X", False), (3, "Y", False)]), "aXbYc")


if __name__ == "__main__":
    unittest.main()
