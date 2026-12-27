# Fonts

The web view's ten families, as `woff2` files that the daemon serves under `/fonts/`. The view
never loads a font from another host (DESIGN.md, Themes).

Each file is the Latin subset Google Fonts serves, copied byte for byte on 2026-11-20, and Instrument Sans on 2026-11-22.
Geist and Geist Mono come from the `geist` npm package, version 1.10.0, cut to the same Latin range
and to the weights the view uses; the command is below. The variable
files cover a weight range, and Mona Sans also its width axis, 75 % to 125 %.

| Family | Files | Themes | License | Copyright |
| ------ | ----- | ------ | ------- | --------- |
| Geist | `geist-400-700.woff2` | Cobalt | [OFL 1.1](OFL-geist.txt) | Vercel, in collaboration with basement.studio |
| Geist Mono | `geist-mono-400-600.woff2` | Cobalt | [OFL 1.1](OFL-geistmono.txt) | Vercel, in collaboration with basement.studio |
| Instrument Sans | `instrument-sans-400-700.woff2` | Graphite | [OFL 1.1](OFL-instrumentsans.txt) | The Instrument Sans Project Authors |
| Mona Sans | `mona-sans-200-900.woff2` | Indigo, Ink | [OFL 1.1](OFL-monasans.txt), Reserved Font Name "Mona" | The Mona Sans Project Authors |
| JetBrains Mono | `jetbrains-mono-400-500.woff2` | Graphite, Indigo, Ink | [OFL 1.1](OFL-jetbrainsmono.txt) | The JetBrains Mono Project Authors |
| EB Garamond | `eb-garamond-400-800.woff2` | Parchment | [OFL 1.1](OFL-ebgaramond.txt) | The EB Garamond Project Authors |
| IBM Plex Sans | `ibm-plex-sans-400-700.woff2` | Parchment | [OFL 1.1](OFL-ibmplexsans.txt), Reserved Font Name "Plex" | IBM Corp.: 2017 in the license, 2019 in the font file |
| IBM Plex Mono | `ibm-plex-mono-400.woff2`, `ibm-plex-mono-500.woff2` | Parchment, Abbey | [OFL 1.1](OFL-ibmplexmono.txt), Reserved Font Name "Plex" | IBM Corp. |
| Alegreya | `alegreya-400-900.woff2` | Abbey | [OFL 1.1](OFL-alegreya.txt) | The Alegreya Project Authors |
| Alegreya Sans | `alegreya-sans-400.woff2` to `alegreya-sans-800.woff2` | Abbey | [OFL 1.1](OFL-alegreyasans.txt) | The Alegreya Sans Project Authors |

The SIL Open Font License 1.1 allows bundling and redistributing the fonts with software, here
inside the `priory` binary, as long as each font keeps its license and copyright notice. These
files do that, and the daemon also serves them in `/licenses.txt`. Each license file is the
family's `OFL.txt` in the google/fonts repository, unchanged, and Geist's is the npm package's
`LICENSE.txt`. A new font needs its license file
here, named `<ID>-<family without dashes>.txt`, or `corepack pnpm web:check` fails. The license forbids selling a font by itself and giving a modified font a Reserved
Font Name. Priory sells nothing. It modifies only Geist's two files, by the subset below, and
Geist has no Reserved Font Name.

A served font's URL ends in `?v=` and the first 8 hex digits of its SHA-256. A test in
`crates/priory/tests/serve/web.rs` fails when a file's bytes and its version disagree, so change
both together.

Geist's two files were cut with fontTools 4 and Brotli:

```sh
LATIN=U+0000-00FF,U+0131,U+0152-0153,U+02BB-02BC,U+02C6,U+02DA,U+02DC,U+0304,U+0308,U+0329,U+2000-206F,U+20AC,U+2122,U+2191,U+2193,U+2212,U+2215,U+FEFF,U+FFFD
fonttools varLib.instancer Geist-Variable.woff2 wght=400:700 -o geist.ttf
pyftsubset geist.ttf --unicodes=$LATIN --layout-features='*' --flavor=woff2 --output-file=geist-400-700.woff2
fonttools varLib.instancer GeistMono-Variable.woff2 wght=400:600 -o geist-mono.ttf
pyftsubset geist-mono.ttf --unicodes=$LATIN --layout-features='*' --flavor=woff2 --output-file=geist-mono-400-600.woff2
```

A browser downloads a family only when text in the active theme, or in an Appearance preview,
uses it.
