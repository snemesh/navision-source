#!/usr/bin/env python3
# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Собирает index.html макета Настроек из page.html (окно), pages.js (страницы) и стилей UI-кита.

Кит (design/prototype/index.html) открывается как файл и не отдаёт свой CSS
соседям, поэтому его <style> и значки P вкладываются в макет при сборке:
макет выглядит как кит и остаётся одним файлом. После правки кита или
page.html — `python3 docs/design/settings-macos/v2/build.py`.
"""
import pathlib, re

here = pathlib.Path(__file__).resolve().parent
kit = (here / "../../../../design/prototype/index.html").resolve().read_text()
css = kit.split("<style>", 1)[1].split("</style>", 1)[0]
icons = re.search(r"const P=\{.*?\n\};", kit, re.S).group(0)
page = (here / "page.html").read_text()
pages = (here / "pages.js").read_text()
out = page.replace("/*KIT_CSS*/", css).replace("/*KIT_ICONS*/", icons).replace("/*PAGES*/", pages)
(here / "index.html").write_text(out)
print("index.html", len(out) // 1024, "КБ")
