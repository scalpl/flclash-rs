"""Lists menu rows whose action would be lost.

Closing a popup drops the conditional and repeated rows in it, so whatever such
a row's own handler does after close() never runs. Reads the code Slint
generated in the last debug build, since a function that is called once is
written back into the row. Exits 1 if it finds any.
"""
import glob
import os
import re
import sys

source = max(glob.glob("target/debug/build/flclash-ui-*/out/app.rs"), key=os.path.getmtime)
code = open(source, encoding="utf8").read()
popups = set(re.findall(r"let popup_instance = (Inner\w+) :: new", code))
parent = {}
for m in re.finditer(r"struct (Inner\w+) \{", code):
    end = code.find("}\n", m.end())
    p = re.search(r"parent : [^;]{0,120}?(Inner\w+)", code[m.end():end])
    if p:
        parent[m.group(1)] = p.group(1)
lost = checked = 0
for m in re.finditer(r"set_callback_handler_erased \(\((Inner\w+) :: ", code):
    name = popup = m.group(1)
    if name in popups:
        continue
    while popup not in popups and popup in parent:
        popup = parent[popup]
    if popup not in popups:
        continue
    checked += 1
    start = code.find("| _self , args | {", m.end()) + 17
    depth, end = 0, start
    while True:
        depth += {"{": 1, "}": -1}.get(code[end], 0)
        if depth == 0:
            break
        end += 1
    body = code[start:end]
    closed = body.find(". close_popup (")
    # A popup closes itself before it shows again: that one is not the row's own.
    if closed < 0 or "show_popup" in body:
        continue
    after = re.findall(r'from \("([^"]+)"\)|r#root_\d+_(\w+) \(|\. (fn_\w+)', body[closed:])
    if after:
        lost += 1
        print(name, "in", popup, ["".join(a) for a in after])
print(f"{checked} handlers in popup rows, {lost} lose their action")
sys.exit(1 if lost or not checked else 0)
