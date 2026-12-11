Copyright 2026 Tether Inc

Licensed under the Apache License, Version 2.0 (the "License");
you may not use this file except in compliance with the License.
You may obtain a copy of the License at

    http://www.apache.org/licenses/LICENSE-2.0

Unless required by applicable law or agreed to in writing, software
distributed under the License is distributed on an "AS IS" BASIS,
WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
See the License for the specific language governing permissions and
limitations under the License.

## Third-party sources

`core/vendor/rustybuzz` is [rustybuzz](https://github.com/harfbuzz/rustybuzz) 0.20.1, under the
MIT license in `core/vendor/rustybuzz/LICENSE`, with two changes: a per-thread cache of glyph
lookups (`src/hb/glyph_cache.rs`, used by `src/hb/face.rs` and
`src/hb/ot/layout/GPOS/pair_pos.rs`) and a table of the general categories of ASCII characters
(`src/hb/unicode.rs`).

`core/vendor/unicode-script` is [unicode-script](https://github.com/unicode-rs/unicode-script)
0.5.9, under the MIT or Apache-2.0 license in that directory, with one change: `char::script`
answers for ASCII characters without searching the script table.

`core/vendor/krilla` is [krilla](https://github.com/LaurenzV/krilla) 0.8.2, under the MIT or
Apache-2.0 license in `core/vendor/krilla/LICENSE_MIT` and `core/vendor/krilla/LICENSE_APACHE`,
with its own acknowledgements in `core/vendor/krilla/NOTICE.md`. It has changes to how glyph
runs are written (`src/content.rs`, `src/text/`) and to how streams are compressed
(`src/stream.rs`).
