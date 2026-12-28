# bare-x-to-pdf

> [!WARNING]
> Note that this is an experimental module, not ready for production use. There are likely bugs or other issues.

Convert office documents to PDF for [Bare](https://github.com/holepunchto/bare).
A native addon with a Rust engine that lays pages out with
[Typst](https://typst.app).

`x` is every format it reads into a PDF today:

| Family                    | Extensions                         |
| ------------------------- | ---------------------------------- |
| Word                      | `.docx`, `.docm`, `.dotx`, `.dotm` |
| Word 97–2003              | `.doc`, `.dot`                     |
| Excel                     | `.xlsx`, `.xlsm`, `.xltx`, `.xltm` |
| Excel 97–2003             | `.xls`, `.xlt`                     |
| PowerPoint                | `.pptx`                            |
| OpenDocument Text         | `.odt`, `.ott`, `.fodt`            |
| OpenDocument Spreadsheet  | `.ods`, `.ots`, `.fods`            |
| OpenDocument Presentation | `.odp`, `.otp`, `.fodp`            |
| Markdown                  | `.md`, `.markdown`                 |

The `from` name for each is the extension without its dot. PDF is the only format a document
converts to, and `preview()` draws one of its pages as a PNG image.
Markdown is CommonMark plus GitHub tables, task lists and strikethrough. Legacy
PowerPoint (`.ppt`), `.pptm`, `.potx`, `.ppsx`, Rich Text and HTML are not read.

## Install

```sh
npm install bare-x-to-pdf
```

The native prebuild is an optional dependency per platform (`bare-x-to-pdf-<platform>-<arch>`),
so an install downloads only the package for its own platform, about 17 MB packed and
42 MB unpacked, plus the main package with the fonts and sources, about 4 MB packed.
Prebuilds exist for android (arm, arm64, x64), darwin (arm64, x64), ios (arm64 and the
arm64 and x64 simulators), linux (arm64, x64) and win32 (x64); other hosts build from a
checkout with the Bare toolchain, CMake 4 and Rust.

To bundle for a different platform, ask npm for that prebuild as well:

```sh
npm install --os=android --cpu=arm64
npm install --os=ios --cpu=arm64
```

### WebAssembly

On Bare 1.36 and later the converter can also run as a WebAssembly addon, sandboxed through
WASI. The `.wasm` prebuild ships in the main package, so there is nothing extra to install.
Import with the `wasi-wasm32` host and a WASI provider. The attributes must be written
inline in the `require` call. The addon needs a random source and read access to the fonts:

```js
const converter = require('bare-x-to-pdf', {
  with: { host: 'wasi-wasm32', wasi: './wasi.js' }
})
```

```js
// wasi.js
const crypto = require('bare-crypto')
const { DirectorySync } = require('bare-directory')
const { HostDirectory } = require('bare-wasi/host')

const fonts = require.resolve('bare-x-to-pdf/package').replace(/package\.json$/, 'fonts')

module.exports = (url) => ({
  version: 'preview1',
  random: (b) => crypto.randomFillSync(b),
  preopens: { [fonts]: new HostDirectory(DirectorySync.open(fonts)) }
})
```

The WebAssembly addon has no thread pool, so `convert()` runs each step of the conversion on
the calling thread and yields to the event loop between steps (see
[Cancelling](#cancelling)). A step can block for half a second or more, so to keep the
thread responsive, run conversions in a [`bare-thread`](https://github.com/holepunchto/bare-thread).
A hostile document can crash the addon with a `RuntimeError` without taking down the process,
but the addon stays unusable in that thread afterwards, so replace the thread.

## Usage

```js
const converter = require('bare-x-to-pdf')

const pdf = await converter.convert(docxBytes, { to: 'pdf' })
```

Input is a `Uint8Array` or `ArrayBuffer` and the result is a `Buffer`. `convert()` runs on
the libuv thread pool and does not block the JavaScript thread; `convertSync()` runs on the
calling thread.

For a thumbnail or a page image, `preview()` draws one page as a PNG without writing a PDF,
or hands back the raw pixels to encode some other way:

```js
const firstPage = await converter.preview(docxBytes)
const thirdPageSharp = await converter.preview(docxBytes, { page: 2, scale: 2 })
const { width, height, data } = await converter.preview(docxBytes, { format: 'rgba' })
```

## API

### `const pdf = await convert(input, options)`

Convert `input` off the JavaScript thread and resolve with a `Buffer`. The input is copied,
so it may be changed or transferred once the call returns. Invalid options and conversion
errors reject the promise.

- `options.to` — target format, `'pdf'`. Required.
- `options.from` — source format; sniffed from the bytes when omitted. Markdown has no
  signature to sniff, so pass `from: 'md'` for it. Markdown images load only from `data:`
  URIs, since the input is bytes with no directory to resolve relative paths against.
- `options.fontsDir` — a directory of fonts to use instead of the bundled set.
- `options.signal` — an `AbortSignal` that cancels the conversion. See
  [Cancelling](#cancelling).

### `const pdf = convertSync(input, options)`

Convert `input` on the calling thread and return a `Buffer`. Takes the same options as
`convert()`.

### `const image = await preview(input[, options])`

Draw one page of `input` off the JavaScript thread and resolve with a `Buffer` holding a PNG
image, 8-bit RGB on white paper. The page is laid out exactly as `convert()` lays it out for
the PDF. Invalid options and conversion errors reject the promise.

- `options.page` — the page to draw, counted from `0`. The first page when omitted. A page
  past the end of the document rejects with an error that says how many pages there are.
- `options.scale` — pixels per point. `1` when omitted, which is 72 pixels per inch and
  612 × 792 pixels for a Letter page; `2` doubles each side. Values below `1` make smaller
  images.
- `options.format` — `'png'` when omitted. With `'rgba'` the result is `{ width, height, data }`
  instead: `data` is a `Buffer` of `width * height * 4` bytes, one red, green, blue and alpha
  byte per pixel in rows from the top. The page is drawn on white paper, so every pixel is
  opaque. This is the shape [`bare-media`](https://github.com/holepunchto/bare-media) encodes
  to JPEG, WebP and other formats, and it skips the PNG encoding.
- `options.from`, `options.fontsDir` and `options.signal` — as for `convert()`.

The document is laid out to find the page, and no PDF is written. A
[long document](#long-documents) is laid out only as far as the chunk that holds the page,
unless it prints a page total, which needs every page counted first.

### `const image = previewSync(input[, options])`

Draw one page of `input` on the calling thread and return what `preview()` resolves with.
Takes the same options.

### `detect(input)`

Sniff the format from the bytes and return `'docx'`, `'pptx'`, `'xlsx'`, `'doc'`, `'xls'`,
`'odt'`, `'ods'`, `'odp'`, `'fodt'`, `'fods'`, `'fodp'` or `null`. Templates and
macro-enabled files report their base format (a `.dotx` is `'docx'`, an `.ots` is
`'ods'`), which converts the same way. Markdown is plain text and always returns `null`.

### `supports(from, to)`

Return whether the `from` → `to` conversion is supported.

### `conversions()`

Return every supported pair as `{ from, to }`.

### `FONTS_DIR`

Path to the bundled fonts directory, resolved with `require.asset`.

## Limits

Documents are often untrusted, so the engine caps what a small file can make it allocate or
lay out. A document past a hard limit is rejected with an error. One past a soft limit still
converts, with the value clamped.

Rejected, with `err.code` set to `'LIMIT'` so an app can tell these apart from a damaged
file:

- An archive part larger than 128 MB uncompressed.
- XML nested more than 512 elements deep.
- An XML part with more than 1,000,000 elements.
- A document whose content needs more than 64 MB of Typst source to lay out, about 8,000
  pages of dense text.
- A spreadsheet that would print more than 30,000 cells.
- A preview that takes more than 50 megapixels to draw, counting the page image and every
  picture, gradient and pattern fill on the page at the size it is drawn. Ask for a smaller
  `scale`.

Clamped:

- Table spans: 1–1,000 columns.
- Text columns: 1–64.
- Pages: 72–14,400 pt on each side, with margins scaled to fit.
- Lengths: NaN and infinity become 0; any other length is held within ±1,000,000 pt.
- List counters: above 32,767, letter and Roman labels fall back to decimal.
- Charts: up to 100,000 points per series (in .xls, 32,000 per series and 256,000 per chart).
- Formulas: nesting depth up to 256.
- Images: more than 50 megapixels, or ones that cannot be decoded, are drawn as blank
  space.
- Tables nested more than 12 deep: the inner tables are flattened into paragraphs.

Spreadsheet pages with no content are not printed, as in LibreOffice Calc.

## Cancelling

A conversion runs as a series of steps: read the document, build the Typst source, lay it out
(one step per chunk for a [long document](#long-documents)), and write the PDF. `convert()`
returns to the event loop after every step and checks `options.signal` before starting the
next one. When the signal has been aborted it frees the conversion and rejects with
`signal.reason`, or with an error whose `err.code` is `'CANCELLED'` if the signal has no
reason. A signal that is already aborted fails the call before any work starts, and
aborting after the conversion has finished changes nothing.

```js
const controller = new AbortController()
const pending = converter.convert(docxBytes, { to: 'pdf', signal: controller.signal })
controller.abort()
```

`AbortController` comes from
[`bare-abort-controller`](https://github.com/holepunchto/bare-abort-controller) where Bare has
no global one. Any object with an `aborted` property works as a signal.

Typst can't stop in the middle of a layout, so an abort takes effect once the step in progress
ends. A document small enough to be laid out in one pass (under about 270 pages) has a single
layout step, as long as its whole layout. A long document's steps each lay out about 270
pages, which takes about 350 ms on a desktop natively and 550 ms in WebAssembly.

`convertSync()` also checks `signal.aborted` between steps, but it blocks its thread, so no
`abort` event can run in the meantime. It only stops early for a signal whose `aborted` can
change from another thread, for example one that reads a `SharedArrayBuffer`.

`preview()` and `previewSync()` run the same steps, with drawing the page in place of writing
the PDF, and check the signal the same way.

## Long documents

Typst keeps every page in memory until a document is laid out, about 1 MB per page of dense
text. A document whose content needs more than 2 MB of Typst source, about 270 pages, is
laid out in chunks of that size instead, each ending where a page starts with a new
paragraph or table, and the chunks are joined into one PDF. Pages, page numbers, totals,
headers, footers and footnote numbers come out as in a single pass, and memory stays near
what one chunk needs: a 5,900-page document peaks at about 510 MB instead of 6 GB.

A chunked PDF is not tagged, since the tags of separate chunks cannot be joined, so it
carries no structure for screen readers. Presentations with speaker notes are always laid
out in a single pass.

## Development

The platform packages in `npm/` are npm workspaces, and each declares its own `os` and `cpu`
so that installs download only one. In a checkout, install with `npm install --force` so npm
links all of them, then build the host prebuild with `npm run prebuild` and run `npm test`.
The fidelity benchmark in `bench/` has its own dependencies: `cd bench && npm install`.

`bare scripts/bench.js --out after.json` times `detect`, `convertSync`, `convert`, each step of
a conversion and a cold start for every file of the corpus, and `scripts/bench-wasm.js` does
the same for the WebAssembly addon in `prebuilds/wasi-wasm32`.
`bare scripts/bench-compare.js before.json after.json` prints the change between two runs.
The step timings follow the steps of a conversion job, which are not quite the stages their
names suggest: the read step also loads the fonts, so it is reported as `read + fonts`, and a
document laid out in chunks exports each chunk inside `layout`, leaving only the merge in
`export`.
With `--lib <directory>` both scripts time another copy of the package, such as a published
version installed elsewhere, on the same inputs. The Benchmark workflow uses that to compare
a branch with the latest release on Linux, macOS, Windows and WebAssembly: run it by hand from
the Actions tab and read the tables in each job's summary.

## Releases

`.github/workflows/publish.yml` runs when a `v*` tag is pushed. Tag the commit whose
`package.json` has that version, after running `npm run packages` to bring the platform
packages to it. The workflow builds every platform, publishes the platform packages and then
the main package through npm trusted publishing, and creates a GitHub release. A tag newer
than npm's current `latest` publishes as `latest`; an older one as `release-<major>.<minor>`.

## License

Apache-2.0. Typst, pulldown-cmark and the other Rust dependencies are Apache-2.0 or MIT.
Liberation, Carlito and Caladea are under the SIL Open Font License (see `fonts/`);
OpenSymbol comes from LibreOffice.
