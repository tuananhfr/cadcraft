"""Builds link01.xlsx, the DATALINK fixture of Master V2 (TB-04/LS link tests).

Run: python -I make_link01.py link01.xlsx   (openpyxl 3.1). The workbook is synthetic: a steel
schedule with a merged, filled, bold Times title, a wrapped red note, number formats (thousands,
percent, date), a formula without a saved value, rich text runs, a theme colour with a tint, a
hidden column, column widths and a tall row; a second sheet to pick by name.
"""
import sys
import datetime
from openpyxl import Workbook
from openpyxl.styles import Alignment, Border, Font, PatternFill, Side
from openpyxl.styles.colors import Color
from openpyxl.cell.rich_text import CellRichText, TextBlock
from openpyxl.cell.text import InlineFont

out = sys.argv[1]
wb = Workbook()
ws = wb.active
ws.title = "Thep"
thin = Side(style="thin", color="000000")
box = Border(top=thin, bottom=thin, left=thin, right=thin)
ws["A1"] = "BẢNG THỐNG KÊ THÉP"
ws.merge_cells("A1:D1")
ws["A1"].font = Font(name="Times New Roman", size=14, bold=True)
ws["A1"].fill = PatternFill("solid", fgColor="FFFF00")
ws["A1"].alignment = Alignment(horizontal="center", vertical="center")
for c in "ABCD":
    ws[c + "1"].border = box
ws["A2"] = "Ghi chú dài\nxuống dòng"
ws["A2"].font = Font(color="FF0000")
ws["A2"].alignment = Alignment(wrap_text=True)
ws["B2"] = 1234.5
ws["B2"].number_format = "#,##0"
ws["C2"] = "=B2*2"
ws["D2"] = 0.125
ws["D2"].number_format = "0.0%"
ws["A3"] = CellRichText(["Thép ", TextBlock(InlineFont(b=True, color="FF0000"), "CB400"), " Φ12"])
ws["B3"] = datetime.date(2026, 11, 25)
ws["B3"].number_format = "dd/mm/yyyy"
ws["C3"] = "ẩn"
ws["D3"] = -42
ws["D3"].number_format = "#,##0.00;(#,##0.00)"
ws["A4"] = "Theme"
ws["D4"] = "=B2*2"
ws["A4"].fill = PatternFill("solid", fgColor=Color(theme=4, tint=0.7999816888943144))
ws.column_dimensions["A"].width = 20
ws.column_dimensions["B"].width = 12
ws.column_dimensions["C"].hidden = True
ws.row_dimensions[2].height = 30
other = wb.create_sheet("Khac")
other["B2"] = "Sheet 2"
wb.save(out)
print("ok", out)
