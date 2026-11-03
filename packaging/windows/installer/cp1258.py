"""Rewrite .wxl files so their Vietnamese text fits Windows code page 1258, which an MSI needs.

    python packaging/windows/installer/cp1258.py packaging/windows/ubot-ui.vi-VN.wxl

Code page 1258 has the base letters (ă â ê ô ơ ư đ ...) but only some of them with a tone mark
built in; the others become the letter followed by a combining tone mark (U+0300 U+0301 U+0303
U+0309 U+0323), which Windows draws the same. Files already in this form are left unchanged.
"""
import sys
import unicodedata

TONES = {"̀", "́", "̃", "̉", "̣"}


def encodable(text):
    try:
        text.encode("cp1258")
        return True
    except UnicodeEncodeError:
        return False


def cp1258(text):
    out, d, i = [], unicodedata.normalize("NFD", text), 0
    while i < len(d):
        j = i + 1
        while j < len(d) and unicodedata.combining(d[j]):
            j += 1
        base, marks = d[i], d[i + 1:j]
        tones = "".join(m for m in marks if m in TONES)
        letter = unicodedata.normalize("NFC", base + "".join(m for m in marks if m not in TONES))
        whole = unicodedata.normalize("NFC", letter + tones)
        out.append(whole if encodable(whole) else letter + tones)
        i = j
    result = "".join(out)
    result.encode("cp1258")  # anything left over is not Vietnamese: fail loudly
    return result


if __name__ == "__main__":
    for path in sys.argv[1:]:
        with open(path, encoding="utf-8") as f:
            text = cp1258(f.read())
        with open(path, "w", encoding="utf-8", newline="") as f:
            f.write(text)
