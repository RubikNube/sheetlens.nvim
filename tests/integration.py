"""Exercise the actual helper, Neovim mappings and an independent XLSX reader."""
import datetime
import json
import os
import shutil
import re
from pathlib import Path
import subprocess
import tempfile
import unittest
from zipfile import ZipFile

import openpyxl
from openpyxl.chart import BarChart, Reference
from openpyxl.worksheet.formula import ArrayFormula

ROOT = Path(__file__).resolve().parents[1]
BIN = Path(os.environ.get("SHEETLENS_BIN", ROOT / "target/debug/sheetlens")).resolve()


def fixture(path):
    book = openpyxl.Workbook()
    sheet = book.active
    sheet.title = "Data"
    sheet["A1"] = "München"
    sheet["B1"] = 10
    sheet["B1"].number_format = "0.00"
    sheet["C1"] = "=B1*2"
    sheet["D1"] = datetime.date(2024, 1, 1)
    sheet["F6"] = "needle"
    sheet["XFD1048576"] = "far"
    sheet["C8"] = ArrayFormula("C8:C9", "=B1:B2*2")
    sheet.merge_cells("D2:E3")
    chart = BarChart()
    chart.add_data(Reference(sheet, min_col=2, min_row=1, max_row=2))
    sheet.add_chart(chart, "B11")
    book.create_sheet("Empty")
    book.create_sheet("Locked").protection.sheet = True
    book.save(path)


class Integration(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.path = Path(folder.name) / "Test Book.xlsx"
        fixture(self.path)
        self.original = self.path.read_bytes()

    def start(self):
        self.proc = subprocess.Popen([BIN], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.addCleanup(self.proc.stdout.close)
        self.addCleanup(self.proc.wait, 5)
        self.addCleanup(self.proc.stdin.close)
        return self.call("open", path=str(self.path))

    def call(self, op, addr="A1", **kwargs):
        print(json.dumps(dict(id=7, op=op, addr=addr, **kwargs)), file=self.proc.stdin, flush=True)
        response = json.loads(self.proc.stdout.readline())
        self.assertEqual(response["id"], 7)
        if "error" in response:
            raise ValueError(response["error"])
        return response["result"]

    def verify(self):
        self.assertEqual(Path(str(self.path) + ".bak").read_bytes(), self.original)
        book = openpyxl.load_workbook(self.path)
        self.assertEqual(book.active["B1"].value, 42)
        self.assertEqual(book.active["B1"].number_format, "0.00")
        self.assertEqual(book.active["C1"].value, "=B1*2")
        self.assertEqual(book["Empty"]["AA20"].value, "=Data!B1*2")
        self.assertTrue(book.calculation.fullCalcOnLoad)
        self.assertTrue(book.calculation.forceFullCalc)
        with ZipFile(self.path) as new, ZipFile(str(self.path) + ".bak") as old:
            self.assertIsNone(new.testzip())
            for name in old.namelist():
                if name not in ("xl/workbook.xml", "xl/worksheets/sheet1.xml", "xl/worksheets/sheet2.xml"):
                    self.assertEqual(old.read(name), new.read(name), name)

    def test_roundtrip(self):
        self.assertEqual(self.start()["sheets"], ["Data", "Empty", "Locked"])
        for addr, sheet in [("D3", 0), ("C8", 0), ("C9", 0), ("A1", 2)]:
            with self.assertRaises(ValueError):
                self.call("clear_cell", addr, sheet=sheet)
        for addr, text in [("B1", "42"), ("A2", "  猫 & < >\nabc  "), ("D1", "2024-02-29"),
                           ("A3", "TRUE"), ("B2", "'=1"), ("A5", "001"), ("D2", "merged")]:
            self.call("set_cell", addr, text=text)
        self.call("set_cell", "AA20", sheet=1, text="=Data!B1*2")
        self.call("clear_cell", "F6")
        self.call("save")
        self.verify()
        sheet = openpyxl.load_workbook(self.path).active
        self.assertEqual(sheet["A2"].value, "  猫 & < >\nabc  ")
        self.assertEqual(sheet["D1"].value.date(), datetime.date(2024, 2, 29))
        self.assertIs(sheet["A3"].value, True)
        self.assertEqual(sheet["B2"].data_type, "s")
        self.assertEqual(sheet["A5"].value, "001")
        self.assertIsNone(sheet["F6"].value)
        self.assertEqual(sheet["D2"].value, "merged")

    def test_calculation_and_shared_strings(self):
        with ZipFile(self.path) as previous:
            files = {name: previous.read(name) for name in previous.namelist()}
        ns = b"http://schemas.openxmlformats.org/spreadsheetml/2006/main"
        rel = b"http://schemas.openxmlformats.org/officeDocument/2006/relationships/"
        files["xl/sharedStrings.xml"] = (
            b'<sst xmlns="' + ns + b'"><si><r><t>shared</t></r><r><t>!</t></r></si></sst>'
        )
        files["xl/calcChain.xml"] = b'<calcChain xmlns="' + ns + b'"><c r="C1" i="1"/></calcChain>'
        for part in (b"sharedStrings", b"calcChain"):
            rels = "xl/_rels/workbook.xml.rels"
            files[rels] = files[rels].replace(
                b"</Relationships>",
                b'<Relationship Type="' + rel + part + b'" Id="' + part + b'" Target="' +
                part + b'.xml"/></Relationships>')
            files["[Content_Types].xml"] = files["[Content_Types].xml"].replace(
                b"</Types>", b'<Override PartName="/xl/' + part +
                b'.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.' +
                part + b'+xml"/></Types>')
        name = "xl/worksheets/sheet1.xml"
        files[name] = re.sub(
            rb"<f>B1\*2</f><v[^>]*>(?:</v>)?", b"<f>B1*2</f><v>20</v>", files[name]).replace(
            b'</row>', b'<c r="F1" t="s"><v>0</v></c></row>', 1)
        with ZipFile(self.path, "w") as new:
            for name, data in files.items():
                new.writestr(name, data)
        self.start()
        self.assertEqual(self.call("get_cell", "C1")["display"], "20")
        self.assertEqual(self.call("get_cell", "F1")["raw"], "shared!")
        self.call("set_cell", "B1", text="21")
        self.assertEqual(self.call("get_cell", "C1")["display"], "~20")
        copied = self.call("copy_range", "C1", rows=1, cols=1)
        self.assertEqual(copied["text"], "20")
        self.call("paste_range", "A10", snapshot=copied["snapshot"])
        self.assertEqual(self.call("get_cell", "A10")["raw"], "=B1*2")
        self.call("save")
        with ZipFile(self.path) as new:
            self.assertNotIn("xl/calcChain.xml", new.namelist())
            self.assertNotIn(b"calcChain", new.read("xl/_rels/workbook.xml.rels"))
            self.assertNotIn(b"calcChain", new.read("[Content_Types].xml"))
        self.assertEqual(openpyxl.load_workbook(self.path).active["F1"].value, "shared!")
        self.assertIsNone(openpyxl.load_workbook(self.path, data_only=True).active["C1"].value)

    @unittest.skipUnless(shutil.which("soffice"), "LibreOffice is unavailable")
    def test_libreoffice(self):
        # Keep the independent conversion small, without a million-row used range.
        book = openpyxl.Workbook()
        book.active["A1"] = 10
        book.active["B1"] = "=A1*2"
        book.save(self.path)
        self.start()
        self.call("paste_range", "A1", text="21")
        self.call("paste_range", "A2", text="42\tTRUE\t84")
        copied = self.call("copy_range", "A2", rows=1, cols=3)
        self.call("paste_range", "A3", snapshot=copied["snapshot"])
        self.call("set_cell", "C1", text="=A1+B1")
        self.call("save")
        folder = self.path.parent
        subprocess.run(["soffice", "-env:UserInstallation=" + (folder / "profile").as_uri(),
                        "--headless", "--convert-to", "csv", "--outdir", str(folder),
                        str(self.path)], check=True, timeout=30)
        self.assertEqual(self.path.with_suffix(".csv").read_text().splitlines(),
                         ["21,42,63", "42,TRUE,84", "42,TRUE,84"])

    def test_conflict(self):
        self.start()
        self.call("set_cell", "A1", text="unsaved")
        self.path.write_bytes(b"external")
        with self.assertRaisesRegex(ValueError, "changed externally"):
            self.call("save")
        self.assertEqual(self.path.read_bytes(), b"external")
        self.assertEqual(self.call("get_cell")["raw"], "unsaved")
        self.path.write_bytes(self.original)
        Path(str(self.path) + ".bak").mkdir()
        with self.assertRaises(ValueError):
            self.call("save")
        self.assertEqual(self.original, self.path.read_bytes())

    def test_signed(self):
        with ZipFile(self.path, "a") as z:
            z.writestr("_xmlsignatures/sig1.xml", "<Signature/>")
        self.assertTrue(self.start()["readonly"])
        with self.assertRaises(ValueError):
            self.call("clear_cell")
        with self.assertRaises(ValueError):
            self.call("sort_range", rows=2, cols=2, column=1, direction="asc")

    def test_sort_roundtrip(self):
        self.start()
        self.call("paste_range", "A2", text="low\t2\toutside\ntie\t10\tfixed\nempty\t\t")
        options = dict(rows=4, cols=2, column=2, direction="asc")
        self.call("sort_range", **options)
        self.call("sort_range", **options)  # Already sorted, no new undo step.
        self.call("save")
        sheet = openpyxl.load_workbook(self.path).active
        self.assertEqual([[c.value for c in row] for row in sheet["A1:B4"]],
                         [["low", 2], ["München", 10], ["tie", 10], ["empty", None]])
        self.assertEqual(sheet["B1"].number_format, "0.00")
        self.assertEqual(sheet["C2"].value, "outside")
        self.assertTrue(self.call("undo")["dirty"])
        self.assertEqual(self.call("get_cell", "A1")["raw"], "München")
        self.assertFalse(self.call("redo")["dirty"])

    def test_sort_guards(self):
        self.start()
        for addr, options, message in [
            ("A1", dict(cols=3), "C1"), ("D2", dict(column=4), "merged"),
            ("B8", dict(column=2), "C8"), ("A1", dict(sheet=2), "Protected"),
            ("A1", dict(column=3), "outside"), ("A1", dict(rows=50001), "100,000"),
            ("A1", dict(direction="bad"), "asc"), ("A1", dict(rows=1, header=True), "header"),
            ("A1048576", {}, "boundaries"),
        ]:
            with self.assertRaisesRegex(ValueError, message):
                self.call("sort_range", addr, **(dict(rows=2, cols=2, column=1, direction="asc") | options))
        self.assertFalse(self.call("get_range", rows=1, cols=1)["dirty"])
        with self.assertRaisesRegex(ValueError, "No more changes"):
            self.call("undo")
        self.call("paste_range", "A2", text="b\t1\na\t2")
        self.call("sort_range", rows=3, cols=3, column=1, direction="asc", header=True)
        self.assertEqual(self.call("get_cell", "A2")["raw"], "a")
        self.assertEqual(self.call("get_cell", "C1")["raw"], "=B1*2")

    def test_sort_neovim(self):
        book = openpyxl.Workbook()
        for row in [("Name", "Score"), ("One", 1), ("Three", 3), ("Two", 2)]:
            book.active.append(row)
        book.save(self.path)
        self.neovim("sort")
        sheet = openpyxl.load_workbook(self.path).active
        self.assertEqual(list(sheet.values), [("Name", "Score"), ("One", 1), ("Two", 2), ("Three", 3)])

    def test_atomic_paste(self):
        self.start()
        self.call("paste_range", "A1", text="42\t\n12\t3")
        self.assertEqual(self.call("get_cell", "B1")["raw"], "")
        self.assertFalse(self.call("undo")["dirty"])
        self.assertEqual(self.call("get_cell", "B1")["raw"], "10")
        for addr, options in [
            ("A1", dict(rows=2, cols=3)), ("D2", {}), ("B8", {}),
            ("XFD1", {}), ("A1", dict(sheet=2)), ("A1", dict(rows=50001, cols=2))
        ]:
            with self.assertRaises(ValueError):
                self.call("paste_range", addr, text="1\t2", **options)
        self.assertEqual(self.call("get_cell", "D2")["raw"], "")
        self.assertEqual(self.call("get_cell", "B8")["raw"], "")
        self.assertTrue(self.call("redo")["dirty"])
        self.call("save")
        self.assertTrue(self.call("undo")["dirty"])
        self.assertEqual(self.call("get_cell", "B1")["raw"], "10")
        self.assertFalse(self.call("redo")["dirty"])
        self.assertFalse(self.call("paste_range", text="")["dirty"])

    def test_no_provider(self):
        self.neovim("no_provider")

    def test_clipboard(self):
        other = self.path.with_name("Other.xlsx")
        other.write_bytes(self.original)
        self.neovim("clipboard", SHEETLENS_OTHER=str(other))
        sheet = openpyxl.load_workbook(other)["Empty"]
        self.assertEqual(sheet["A1"].data_type, "f")
        self.assertEqual(sheet["B1"].value, 12)
        self.assertIs(sheet["C1"].value, True)
        self.assertEqual(sheet["B2"].data_type, "s")
        self.assertEqual(sheet["B2"].value, "=1+1")
        self.assertEqual(sheet["C2"].value, datetime.date(2024, 2, 29))

    def neovim(self, script, **extra):
        env = dict(os.environ, **extra, SHEETLENS_BIN=str(BIN), SHEETLENS_TEST=str(self.path),
                   NVIM_LOG_FILE=str(self.path.parent / "nvim.log"))
        subprocess.run(["nvim", "--headless", "-i", "NONE", "-u", "NONE",
                        "--cmd", "set loadplugins",
                        "--cmd", "lua vim.opt.rtp:prepend(vim.fn.getcwd()); require('sheetlens').setup({backend=vim.env.SHEETLENS_BIN})",
                        str(self.path), f"+luafile tests/{script}.lua"],
                       env=env, cwd=ROOT, timeout=30, check=True)

    def test_neovim(self):
        self.neovim("headless")
        self.verify()
        self.assertEqual(openpyxl.load_workbook(self.path).active["B4"].value, 42)


if __name__ == "__main__":
    unittest.main()
