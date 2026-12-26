# Languages

JellyVision's texts stand in the code, in English. Every other language is one file in this folder.

## Adding one

1. Copy `template.json` to a file named after the language, such as `de.json` or `pt-BR.json`.
2. Fill in the top:
   - `code`: the same letters as the file's name. It is how the system's language is recognised.
   - `name`: what the language calls itself, such as `Deutsch`.
   - `plurals`: how it counts, see below.
3. Translate. Each line has the English text on the left and the translation on the right.
   What stays `""` shows in English, so a file is of use before it is complete.
4. Build. There is nothing to register: the file is found, and "Language" shows up in the settings.
5. Run `cargo test -p jellyvision-ui lang`. It says which line of a file has something wrong.

A name in curly brackets, such as `{title}`, is where a value goes. Keep the name as it is, and put
it wherever the sentence needs it.

## Counting

A text about a number has a list instead of one translation, with a form for each way of counting:

| `plurals`     | Forms, in this order                       | For example                      |
| ------------- | ------------------------------------------ | -------------------------------- |
| `none`        | always the same                            | Japanese, Chinese, Korean        |
| `one`         | 1; anything else                           | German, Spanish, Italian, Dutch  |
| `zero-one`    | 0 and 1; anything else                     | French, Brazilian Portuguese     |
| `east-slavic` | 1, 21, 31…; 2 to 4, 22 to 24…; the rest    | Russian, Ukrainian               |
| `polish`      | 1; 2 to 4, 22 to 24…; the rest             | Polish                           |
| `czech`       | 1; 2 to 4; the rest                        | Czech, Slovak                    |
| `arabic`      | 0; 1; 2; 3 to 10…; 11 to 99…; the rest     | Arabic                           |

```json
"{n} titles": ["{n} titul", "{n} tituly", "{n} titulů"]
```

## In the code

Every text that is shown goes through one of these, from `src/lang.rs`:

- `tr("Play")`
- `trf!("Resume {what}", what = name)` with values in it
- `count("{n} title", "{n} titles", n)` with a number in it
- `later("Play")` in a table, for whoever shows it to pass to `tr`

After adding or changing one, write the template again:

```
cargo run -p jellyvision-ui --example texts
```

A test fails when the template is out of date, and another goes through the pages looking for texts
that don't ask for their translation.
