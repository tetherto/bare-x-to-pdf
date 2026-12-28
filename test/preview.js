const test = require('brittle')
const fs = require('bare-fs')
const path = require('bare-path')
const AbortController = require('bare-abort-controller')
const converter = require('..')

const fixture = (name) => fs.readFileSync(path.join(__dirname, 'fixtures', name))
const corpus = (name) => fs.readFileSync(path.join(__dirname, '..', 'bench', 'corpus', name))

const SIGNATURE = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])
const RGB = 2

function inspect(png) {
  return {
    isPng: png.subarray(0, 8).equals(SIGNATURE),
    width: png.readUInt32BE(16),
    height: png.readUInt32BE(20),
    bitDepth: png[24],
    colorType: png[25]
  }
}

async function rejection(promise) {
  try {
    await promise
  } catch (err) {
    return err
  }
  return null
}

function thrown(fn) {
  try {
    fn()
  } catch (err) {
    return err
  }
  return null
}

test('previews the first page as a png at 72 pixels per inch', async (t) => {
  const png = await converter.preview(fixture('sdk-sample.docx'))
  t.ok(Buffer.isBuffer(png))
  t.alike(inspect(png), { isPng: true, width: 612, height: 792, bitDepth: 8, colorType: RGB })
})

test('page picks the page to preview, counted from 0', async (t) => {
  const pptx = corpus('sdk-sample.pptx')
  const first = await converter.preview(pptx)
  t.alike(inspect(first), { isPng: true, width: 720, height: 405, bitDepth: 8, colorType: RGB })
  t.ok(first.equals(await converter.preview(pptx, { page: 0 })))
  t.ok(first.equals(await converter.preview(pptx, { page: null, scale: null })))

  const last = await converter.preview(pptx, { page: 3 })
  t.is(inspect(last).width, 720)
  t.absent(last.equals(first))

  const err = await rejection(converter.preview(pptx, { page: 4 }))
  t.is(err.message, 'page 4 is out of range: the document has 4 pages, counted from 0')
})

test('scale sets the pixels per point', async (t) => {
  const pptx = corpus('sdk-sample.pptx')
  const double = inspect(await converter.preview(pptx, { scale: 2 }))
  t.is(double.width, 1440)
  t.is(double.height, 810)
  const quarter = inspect(await converter.preview(pptx, { scale: 0.25 }))
  t.is(quarter.width, 180)
  t.is(quarter.height, 101)
})

test('format rgba gives raw pixels with their size', async (t) => {
  const pptx = corpus('sdk-sample.pptx')
  const pixels = await converter.preview(pptx, { format: 'rgba', scale: 0.5 })
  t.alike(Object.keys(pixels), ['width', 'height', 'data'])
  t.is(pixels.width, 360)
  t.is(pixels.height, 203)
  t.ok(Buffer.isBuffer(pixels.data))
  t.is(pixels.data.length, 360 * 203 * 4)

  let opaque = true
  for (let i = 3; i < pixels.data.length; i += 4) opaque = opaque && pixels.data[i] === 255
  t.ok(opaque, 'every pixel is opaque')
  t.ok(new Set(pixels.data).size > 2, 'the slide is drawn')

  const sync = converter.previewSync(pptx, { format: 'rgba', scale: 0.5 })
  t.is(sync.width, 360)
  t.ok(sync.data.equals(pixels.data))

  const png = await converter.preview(pptx, { scale: 0.5 })
  t.ok(png.equals(await converter.preview(pptx, { format: 'png', scale: 0.5 })))
  t.ok(png.equals(await converter.preview(pptx, { format: null, scale: 0.5 })))

  const tiled = await converter.preview(corpus('lo-framebackgrounds.odt'), {
    format: 'rgba',
    scale: 0.1
  })
  t.is(tiled.data.length, tiled.width * tiled.height * 4)
  t.is(tiled.width, 60)
})

test('a small scale still draws a page with pattern fills', async (t) => {
  const odt = corpus('lo-framebackgrounds.odt')
  for (const [scale, width, height] of [
    [1, 595, 842],
    [0.15, 89, 126],
    [0.05, 30, 42]
  ]) {
    const png = inspect(await converter.preview(odt, { scale }))
    t.alike(png, { isPng: true, width, height, bitDepth: 8, colorType: RGB }, `scale ${scale}`)
  }
})

test('previews every family of document', async (t) => {
  const inputs = [
    [fixture('minimal-table-unicode.docx'), {}],
    [fixture('lo-formats.xls'), {}],
    [corpus('odf-cond-format.ods'), {}],
    [corpus('odf-sdk-sample.odp'), {}],
    [Buffer.from('# Title\n\nSome **bold** text.\n'), { from: 'md' }]
  ]
  for (const [input, opts] of inputs) {
    const png = inspect(await converter.preview(input, opts))
    t.ok(png.isPng)
    t.ok(png.width >= 72 && png.height >= 72)
  }
})

test('previews a page of a document long enough to be laid out in chunks', async (t) => {
  const paragraphs = Array.from(
    { length: 20000 },
    (_, i) => `Paragraph ${i} with enough words to fill a line of body text in the document.\n`
  )
  const markdown = Buffer.from(paragraphs.join('\n'))
  const first = await converter.preview(markdown, { from: 'md' })
  const later = await converter.preview(markdown, { from: 'md', page: 400 })
  t.ok(inspect(first).isPng)
  t.ok(inspect(later).isPng)
  t.absent(later.equals(first))

  const docx = fixture('long-text.docx')
  t.ok(inspect(await converter.preview(docx, { page: 649 })).isPng)
  const err = await rejection(converter.preview(docx, { page: 650 }))
  t.is(err.message, 'page 650 is out of range: the document has 650 pages, counted from 0')
})

test('previewSync previews on the calling thread and throws on failure', async (t) => {
  const pptx = corpus('sdk-sample.pptx')
  const png = converter.previewSync(pptx, { page: 1, scale: 1.5 })
  t.is(inspect(png).width, 1080)
  t.ok(png.equals(await converter.preview(pptx, { page: 1, scale: 1.5 })))
  t.exception(() => converter.previewSync(pptx, { page: 1000 }), /out of range/)
  t.exception(() => converter.previewSync(Buffer.from('PK\x03\x04garbage')))
})

test('a preview larger than 50 megapixels is rejected as a limit', async (t) => {
  const docx = fixture('sdk-sample.docx')
  const err = await rejection(converter.preview(docx, { scale: 20 }))
  t.is(err.code, 'LIMIT')
  t.ok(/smaller scale/.test(err.message), err.message)
  t.is(thrown(() => converter.previewSync(docx, { scale: 20 })).code, 'LIMIT')
})

test('preview rejects invalid options and input', async (t) => {
  const docx = fixture('minimal-table-unicode.docx')
  for (const page of [-1, 1.5, NaN, '1', 2 ** 32]) {
    await t.exception.all(converter.preview(docx, { page }), /opts.page/)
    t.exception.all(() => converter.previewSync(docx, { page }), /opts.page/)
  }
  for (const scale of [0, -1, NaN, Infinity, '2']) {
    await t.exception.all(converter.preview(docx, { scale }), /opts.scale/)
    t.exception.all(() => converter.previewSync(docx, { scale }), /opts.scale/)
  }
  for (const format of ['jpeg', 'RGBA', 1, true]) {
    await t.exception.all(converter.preview(docx, { format }), /opts.format/)
    t.exception.all(() => converter.previewSync(docx, { format }), /opts.format/)
  }
  await t.exception.all(converter.preview(docx, { from: 1 }), /opts.from/)
  await t.exception.all(converter.preview(docx, { fontsDir: 1 }), /opts.fontsDir/)
  await t.exception.all(converter.preview(docx, { signal: true }), /opts.signal/)
  await t.exception.all(converter.preview('not bytes'), /expected a Uint8Array/)
  await t.exception(converter.preview(Buffer.from('nope')), /could not detect/)
  await t.exception(converter.preview(docx, { from: 'pdf' }), /pdf is not supported/)
  await t.exception(converter.preview(docx, { from: 'constructor' }), /not supported/)
})

test('preview stops for an aborted signal', async (t) => {
  const docx = fixture('long-text.docx')
  const reason = new Error('stop')

  const aborted = new AbortController()
  aborted.abort(reason)
  t.is(await rejection(converter.preview(docx, { signal: aborted.signal })), reason)
  t.is(
    thrown(() => converter.previewSync(docx, { signal: aborted.signal })),
    reason
  )

  const controller = new AbortController()
  const pending = converter.preview(docx, { page: 649, signal: controller.signal })
  controller.abort(reason)
  t.is(await rejection(pending), reason)

  const signal = new AbortController().signal
  t.ok((await converter.preview(docx, { signal })).equals(await converter.preview(docx)))
})
