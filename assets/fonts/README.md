# Bundled fonts

All fonts are licensed under the SIL Open Font License 1.1 (see the `OFL*.txt` files).
They are embedded in the `reframe-fx` crate (`include_bytes!`) so text rendering and its tests
need no system fonts.

| File | Source | SHA-256 |
|------|--------|---------|
| `NotoSans-Regular.ttf` | https://github.com/notofonts/notofonts.github.io/raw/main/fonts/NotoSans/hinted/ttf/NotoSans-Regular.ttf | `478c558ea716033cd60c03438f628dfa75694dcf6b5f6d505a2f05fd2b4f3823` |
| `NotoSans-Bold.ttf` | https://github.com/notofonts/notofonts.github.io/raw/main/fonts/NotoSans/hinted/ttf/NotoSans-Bold.ttf | `1df075a380fc7cb898acf64c1f7b3b4dd780de3caa860178bf929de35817a913` |
| `NotoSansArabic-Regular.ttf` | https://github.com/notofonts/notofonts.github.io/raw/main/fonts/NotoSansArabic/hinted/ttf/NotoSansArabic-Regular.ttf | `bdff3e5659d67e67def05b33f749683b9376ae819d65d3dd62ac4640b3aaef48` |
| `Anton-Regular.ttf` | https://github.com/google/fonts/raw/main/ofl/anton/Anton-Regular.ttf | `a4ba3a92350ebb031da0cb47630ac49eb265082ca1bc0450442f4a83ab947cab` |
| `Bangers-Regular.ttf` | https://github.com/google/fonts/raw/main/ofl/bangers/Bangers-Regular.ttf | `4160a7311de9342674cce9160cde9fcbb30f48190397d86ff1b70b455af65824` |
| `BebasNeue-Regular.ttf` | https://github.com/google/fonts/raw/main/ofl/bebasneue/BebasNeue-Regular.ttf | `08e4623805102d819f58601e46e345648846075e363b2ceb23313c2d1c83ec73` |
| `Caveat.ttf` | https://github.com/google/fonts/raw/main/ofl/caveat/Caveat%5Bwght%5D.ttf | `0bdb6b660482d31531b3945849fba5916b3ef8695da7024a9e6b9ee3c4157988` |
| `DMSerifDisplay-Regular.ttf` | https://github.com/google/fonts/raw/main/ofl/dmserifdisplay/DMSerifDisplay-Regular.ttf | `8cc3643535edf039aa5d95440a8542735e9197e4f4b8d9303e980fefbf5ab616` |
| `Fredoka.ttf` | https://github.com/google/fonts/raw/main/ofl/fredoka/Fredoka%5Bwdth,wght%5D.ttf | `2ba02e68b152868aef9ba28e24b3648c7d457fe6f25c761f2c2c53fb61a73fc8` |
| `Inter.ttf` | https://github.com/google/fonts/raw/main/ofl/inter/Inter%5Bopsz,wght%5D.ttf | `29160a80ff49ddcab2c97711247e08b1fab27a484a329ce8b813d820dc559031` |
| `JetBrainsMono.ttf` | https://github.com/google/fonts/raw/main/ofl/jetbrainsmono/JetBrainsMono%5Bwght%5D.ttf | `48715a42ec242c21e9f02692891e147d022299a52e48d5e413e1a942193ffeda` |
| `Oswald.ttf` | https://github.com/google/fonts/raw/main/ofl/oswald/Oswald%5Bwght%5D.ttf | `5b38c246e255a12f5712d640d56bcced0472466fc68983d2d0410ec0457c2817` |
| `Pacifico-Regular.ttf` | https://github.com/google/fonts/raw/main/ofl/pacifico/Pacifico-Regular.ttf | `5b6c0d5334a7bf77dea52b975c5a0c408878c0f7115ed5b6fb151f634b7bf701` |
| `PlayfairDisplay.ttf` | https://github.com/google/fonts/raw/main/ofl/playfairdisplay/PlayfairDisplay%5Bwght%5D.ttf | `c40f2293766a503bc70cce9e512ef844a4ccb7cbcde792fe2ea31d191917d8d6` |
| `SpaceGrotesk.ttf` | https://github.com/google/fonts/raw/main/ofl/spacegrotesk/SpaceGrotesk%5Bwght%5D.ttf | `acad6de1fc93436f5c0f1f4137751ef04f1aea3063e7036535970ffcfbd79f72` |
| `OFL.txt` | https://raw.githubusercontent.com/notofonts/latin-greek-cyrillic/main/OFL.txt | `cee9892f9f0cc8fe882c9e9537ee6a89621d86ee7ceaf70b02e2b2b1c25c061a` |
| `OFL-Arabic.txt` | https://raw.githubusercontent.com/notofonts/arabic/main/OFL.txt | `a7a5a25eb188bf1cd96982030d53e23c33485c69b1044a562254226857ee13af` |

The licence of each family from google/fonts is beside it as `OFL-<family>.txt`.

Noto downloaded 2026-11-28, the others 2026-12-24. Verify with `shasum -a 256 *.ttf *.txt` against the table.
