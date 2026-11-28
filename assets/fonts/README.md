# Bundled fonts

All fonts are licensed under the SIL Open Font License 1.1 (see `OFL.txt`, `OFL-Arabic.txt`).
They are embedded in the `reframe-fx` crate (`include_bytes!`) so text rendering and its tests
need no system fonts.

| File | Source | SHA-256 |
|------|--------|---------|
| `NotoSans-Regular.ttf` | https://github.com/notofonts/notofonts.github.io/raw/main/fonts/NotoSans/hinted/ttf/NotoSans-Regular.ttf | `478c558ea716033cd60c03438f628dfa75694dcf6b5f6d505a2f05fd2b4f3823` |
| `NotoSans-Bold.ttf` | https://github.com/notofonts/notofonts.github.io/raw/main/fonts/NotoSans/hinted/ttf/NotoSans-Bold.ttf | `1df075a380fc7cb898acf64c1f7b3b4dd780de3caa860178bf929de35817a913` |
| `NotoSansArabic-Regular.ttf` | https://github.com/notofonts/notofonts.github.io/raw/main/fonts/NotoSansArabic/hinted/ttf/NotoSansArabic-Regular.ttf | `bdff3e5659d67e67def05b33f749683b9376ae819d65d3dd62ac4640b3aaef48` |
| `OFL.txt` | https://raw.githubusercontent.com/notofonts/latin-greek-cyrillic/main/OFL.txt | `cee9892f9f0cc8fe882c9e9537ee6a89621d86ee7ceaf70b02e2b2b1c25c061a` |
| `OFL-Arabic.txt` | https://raw.githubusercontent.com/notofonts/arabic/main/OFL.txt | `a7a5a25eb188bf1cd96982030d53e23c33485c69b1044a562254226857ee13af` |

Downloaded 2026-11-28. Verify with `shasum -a 256 *.ttf *.txt` against the table.
