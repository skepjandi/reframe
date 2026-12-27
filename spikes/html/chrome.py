"""Draws the same frames with Chrome: python chrome.py <pages> <out>"""

import pathlib
import re
import sys

from playwright.sync_api import sync_playwright

pages, out = map(pathlib.Path, sys.argv[1:3])
out.mkdir(parents=True, exist_ok=True)
with sync_playwright() as playwright:
    browser = playwright.chromium.launch()
    print(browser.version)
    for file in sorted(pages.glob("*.html")):
        html = file.read_text()
        width, height = map(int, re.search(r"size:\s*(\d+)x(\d+)", html).groups())
        page = browser.new_page(viewport={"width": width, "height": height})
        page.set_content(html)
        page.evaluate("document.fonts.ready")
        for frame in (0, 15, 45, 90, 120):
            page.evaluate(
                "ms => document.getAnimations().forEach(one => { one.pause(); one.currentTime = ms })",
                frame / 30 * 1000,
            )
            page.screenshot(
                path=out / f"{file.stem}-chrome-{frame:03}.png", omit_background=True
            )
        page.close()
    browser.close()
