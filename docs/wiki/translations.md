# Translations

**Status: Implemented** (choosing a language, catalogues, checks). There is no finished language besides English yet: each needs somebody who speaks it and stays with it.

## Add or improve a language

1. `scripts/update-translations.sh pt-BR` writes `crates/app/i18n/pt-BR.ts` with every text of the interface. It needs Qt's `lupdate` and `lrelease`.
2. Open the file in Qt Linguist, or in any editor for `.ts` files. Mark a text as finished only when you have read it in its place.
   - `%1`, `%2` stand for values. Keep all of them; their order may change.
   - `%n` is a number. Fill in every plural form that the editor shows.
   - Texts under *Rust* are names of effects and presets, and messages.
   - Leave file formats, codec names and keys as they are.
3. Run the script again without a code. It compiles `pt-BR.qm`, which the app contains.
4. Start the app and choose the language in the project menu under *Language*. Look at the phone layout too (`cargo xtask run`, then make the window narrow).
5. Open a pull request with both files. Say whether you will look after the language. Machine translation is fine for a draft, but texts stay unfinished until a speaker has read them.

The app shows a text that is not translated in English.

## Write text that can be translated

- In QML every text goes through `qsTr("…")`. `cargo xtask translations --wrap` puts it around new texts; a test fails when one is missing. For a string that only looks like text, add `// not text` to its line, or put a longer part between `// not text below` and `// text again`.
- One sentence is one text. Not `"Close " + name`, but `qsTr("Close %1").arg(name)`: other languages have another order.
- Numbers of things: `count === 1 ? qsTr("1 clip") : qsTr("%n clips", "", count)`. `%n` lets each language use its own plural forms.
- Messages from Rust are shown with `Format.told(text)`, names with `Language.of(text, Language.shown)`. Rust itself stays English, and so do the command line and the agent.
- After changing a message in Rust: `cargo xtask translations`. After a new effect or preset: `REFRAME_UPDATE=1 cargo test -p reframe-session --test names`.
- Leave room: many languages need 40% more than English.

## How it works

`cpp/language.cpp` installs a `QTranslator` and lets the QML engine evaluate all texts again, so a change shows at once. `""` follows the system; an unknown language is English. A project stores ids only and does not change with the language.

Messages from Rust are finished sentences. `src/messages.rs` finds the pattern that a sentence was made from in `i18n/messages.txt` (`clip %1 is gone`), translates that, and puts the values back. So 500 places in the code did not have to change, and the texts of the command line are the same as before.

In languages read from right to left, the layout is mirrored. The timeline, the player, curves and colour fields are not: time and pictures have no reading direction.

Decimals are written with the sign of the system's region (`Format.number`, `Format.local`). Timecode, the ruler and the rates of a canvas are the same everywhere.

## The test languages

`test` marks every text and makes it 40% longer: `[Éxpórt····]`. What shows without brackets is not translatable. `test-rtl` also mirrors the layout. The interface self-test checks all three layouts in both. To see it: `cargo xtask run -- --e2e-language=test`.
