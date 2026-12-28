const test = require('brittle')
const fs = require('bare-fs')
const os = require('bare-os')
const path = require('bare-path')
const converter = require('..')
const { binding } = require('../binding')

const dir = path.join(__dirname, 'fixtures', 'hostile')
const hostile = (name) => fs.readFileSync(path.join(dir, name))
const markdown = Buffer.from('# Title\n')

const REJECTED = {
  'deep-custom-xml.docx': /nested/,
  'deep-hyperlink.docx': /nested/,
  'deep-sdt.docx': /nested/,
  'deep-unknown-elements.docx': /nested/,
  'deep-unknown-elements.pptx': /nested/,
  'nested-tables-2000.docx': /nested/,
  'dense-cells.xlsx': /too large/,
  'many-paragraphs.docx': /too large to convert/,
  'text-volume-huge.docx': /too large to convert/,
  'ods-repeated-cells.ods': /too large/
}

const PREVIEW_REJECTED = {
  'gradient-frame-huge.fodt': /pictures and fills/,
  'hatch-distance-huge.fodt': /pictures and fills/,
  'picture-stretched-huge.fodt': /pictures and fills/,
  'pictures-stretched-many.fodp': /pictures and fills/
}

const cases = fs
  .readdirSync(dir)
  .filter((name) => !name.startsWith('detect-'))
  .sort()

for (const name of cases) {
  test(`hostile input ${name} converts or fails cleanly`, async (t) => {
    const from = name.endsWith('.md') ? 'md' : undefined
    const pending = converter.convert(hostile(name), { from, to: 'pdf' })
    if (REJECTED[name]) {
      const err = await pending.then(
        () => null,
        (err) => err
      )
      t.ok(err, 'rejected')
      t.ok(REJECTED[name].test(err.message), err.message)
      t.is(err.code, 'LIMIT')
    } else {
      const pdf = await pending
      t.is(pdf.subarray(0, 5).toString(), '%PDF-')
    }
  })

  test(`hostile input ${name} previews or fails cleanly`, async (t) => {
    const from = name.endsWith('.md') ? 'md' : undefined
    for (const scale of [1, 0.1]) {
      const expected = REJECTED[name] || (scale === 1 && PREVIEW_REJECTED[name])
      const outcome = await converter.preview(hostile(name), { from, scale }).then(
        (png) => png,
        (err) => err
      )
      if (Buffer.isBuffer(outcome)) {
        t.absent(expected, `scale ${scale}: drawn`)
        t.is(outcome.toString('latin1', 1, 4), 'PNG')
      } else {
        t.is(outcome.code, 'LIMIT', `scale ${scale}: ${outcome.message}`)
        if (expected) t.ok(expected.test(outcome.message), outcome.message)
      }
    }
  })
}

test('errors that are not limits carry no LIMIT code', async (t) => {
  const err = await converter
    .convert(Buffer.from('PK\x03\x04garbage'), { from: 'docx', to: 'pdf' })
    .then(
      () => null,
      (err) => err
    )
  t.ok(err, 'rejected')
  t.not(err.code, 'LIMIT')
})

test('convertSync sets the LIMIT code too', (t) => {
  try {
    converter.convertSync(hostile('many-paragraphs.docx'), { to: 'pdf' })
    t.fail('converted')
  } catch (err) {
    t.is(err.code, 'LIMIT')
  }
})

test('rejects option values that are not strings', async (t) => {
  for (const fontsDir of [123, true, new String(converter.FONTS_DIR), {}, [converter.FONTS_DIR]]) {
    await t.exception.all(
      converter.convert(markdown, { from: 'md', to: 'pdf', fontsDir }),
      /fontsDir must be a string/
    )
    t.exception.all(
      () => converter.convertSync(markdown, { from: 'md', to: 'pdf', fontsDir }),
      /fontsDir must be a string/
    )
  }
  await t.exception.all(
    converter.convert(markdown, { from: 123, to: 'pdf' }),
    /from must be a string/
  )
  await t.exception.all(
    converter.convert(markdown, { from: 'md', to: new String('pdf') }),
    /to must be a string/
  )
  await t.exception.all(
    converter.convert(markdown, { from: 'md', to: 'pdf', fontsDir: converter.FONTS_DIR + '\0x' }),
    /NUL/
  )
})

test('the raw binding validates its arguments', (t) => {
  const fonts = converter.FONTS_DIR
  for (const input of [123, {}, null, new ArrayBuffer(8), new DataView(new ArrayBuffer(8))]) {
    t.exception.all(() => binding.convertSync(input, 'md', 'pdf', fonts), /Uint8Array/)
  }
  t.exception.all(
    () => binding.convertSync(new Int16Array(markdown.length), 'md', 'pdf', fonts),
    /Uint8Array/
  )
  t.exception.all(() => binding.convertSync(markdown, 123, 'pdf', fonts), /strings/)
  t.exception.all(() => binding.convertSync(markdown, 'md\0x', 'pdf', fonts), /NUL/)
  t.exception.all(() => binding.convertSync(markdown, 'md', 'pdf', fonts + '\0x'), /NUL/)
  t.exception.all(() => binding.createJob(123, 'md', 'pdf', fonts), /Uint8Array/)
  t.exception.all(() => binding.createJob(markdown, 'md', 'pdf', 123), /strings/)
})

test('detects formats from zip entry names and the flat XML root', (t) => {
  t.is(converter.detect(hostile('detect-xlsx-with-word-text.xlsx')), 'xlsx')
  t.is(converter.detect(hostile('detect-bom.fodt')), 'fodt')
  t.is(converter.detect(hostile('detect-late-marker.fodt')), 'fodt')
  t.is(converter.detect(hostile('detect-zip-no-markers.zip')), null)
  t.is(converter.detect(Buffer.from('<?xml version="1.0"?><!-- office:document --><html/>')), null)
  t.is(converter.detect(Buffer.from('PK\x03\x04')), null)
})

test('detects flat XML behind declarations and comments, and its kind', (t) => {
  const root = (attributes) => `<office:document ${attributes}>`
  const spreadsheet = 'office:mimetype="application/vnd.oasis.opendocument.spreadsheet"'
  const presentation = 'office:mimetype="application/vnd.oasis.opendocument.presentation"'
  const detect = (text) => converter.detect(Buffer.from(text))

  t.is(detect(`<?xml version="1.0"?>\n<!-- note -->\n<!DOCTYPE x>\n${root(spreadsheet)}`), 'fods')
  t.is(detect(root(presentation)), 'fodp')
  t.is(detect(root(`${presentation} ${spreadsheet}`)), 'fods')
  t.is(detect(root('office:version="1.3"')), 'fodt')
  t.is(detect('<office:document'), null)
  t.is(detect('<?xml version="1.0"'), null)
  t.is(detect('<!-- never closed <office:document>'), null)
  t.is(detect('<!DOCTYPE never closed'), null)
  t.is(detect(' '.repeat(70000) + root(spreadsheet)), null)
})

test('detects compound files from their directory, or else from stream names', (t) => {
  const corpus = (name) => fs.readFileSync(path.join(__dirname, '..', 'bench', 'corpus', name))
  const header = Buffer.from([0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1])
  const name = (text) => Buffer.from(text + '\0', 'utf16le')

  t.is(converter.detect(corpus('lo-bordercolours.doc')), 'doc')
  t.is(converter.detect(corpus('lo-cellformat.xls')), 'xls')

  const truncated = corpus('lo-cellformat.xls').subarray(0, 600)
  t.is(converter.detect(truncated), 'doc', 'a directory out of reach falls back to the default')

  t.is(converter.detect(Buffer.concat([header, name('Workbook')])), 'xls')
  t.is(converter.detect(Buffer.concat([header, name('Book')])), 'xls')
  t.is(converter.detect(Buffer.concat([header, name('Workbook'), name('WordDocument')])), 'doc')
  t.is(converter.detect(Buffer.concat([header, Buffer.alloc(600), name('Workbook')])), 'xls')
})

test('skips font files it cannot read', async (t) => {
  const fonts = path.join(os.tmpdir(), `bare-x-to-pdf-fonts-${Date.now()}`)
  fs.mkdirSync(path.join(fonts, 'directory.ttf'), { recursive: true })
  fs.copyFileSync(
    path.join(converter.FONTS_DIR, 'LiberationSerif-Regular.ttf'),
    path.join(fonts, 'LiberationSerif-Regular.ttf')
  )
  t.teardown(() => fs.rmSync(fonts, { recursive: true, force: true }))
  const pdf = await converter.convert(markdown, { from: 'md', to: 'pdf', fontsDir: fonts })
  t.is(pdf.subarray(0, 5).toString(), '%PDF-')
})
