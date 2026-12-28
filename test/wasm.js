const test = require('brittle')
const fs = require('bare-fs')
const path = require('bare-path')
const crypto = require('bare-crypto')
const instantiate = require('bare-wasm-abi')
const { MemoryDirectory } = require('bare-wasi/memory')
const { spawnSync } = require('bare-subprocess')
const converter = require('..')
const { binding: native } = require('../binding')

// The WebAssembly addon is built with
//   bare-make generate --build build-wasm --platform wasi --arch wasm32
//   bare-make build --build build-wasm
// and these tests are skipped when it hasn't been.
const build = path.join(__dirname, '..', 'build-wasm')
const name = fs.existsSync(build) && fs.readdirSync(build).find((n) => n.endsWith('.wasm'))
const bytes = name ? fs.readFileSync(path.join(build, name)) : null
const skip = bytes === null

const fixtures = path.join(__dirname, 'fixtures')
const hostile = path.join(fixtures, 'hostile')
const markdown = Buffer.from('# Title\n')

// These carry the value 2^44, which `usize` can't hold on wasm32, so the core
// falls back where 64-bit builds clamp. They render, just not identically.
const DIFFERS_ON_32_BIT = [
  'colspan-huge.odt',
  'gridspan-huge.docx',
  'gridspan-max.docx',
  'text-space-count-huge.odp',
  'text-space-count-huge.ods',
  'text-space-count-huge.odt',
  'text-space-count-max.odt'
]

const fonts = {}
for (const font of fs.readdirSync(converter.FONTS_DIR)) {
  fonts[font] = fs.readFileSync(path.join(converter.FONTS_DIR, font))
}

// The guest sees only what it's given: a random source for Rust's `HashMap`
// and the bundled fonts at `/fonts`.
function load(opts = { random: (b) => crypto.randomFillSync(b) }) {
  return instantiate(bytes, {
    wasi: { version: 'preview1', preopens: { '/fonts': new MemoryDirectory(fonts) }, ...opts }
  })
}

function attempt(fn) {
  try {
    return { pdf: Buffer.from(fn()) }
  } catch (err) {
    return { err }
  }
}

test('the wasm addon exports only synchronous calls', { skip }, (t) => {
  t.alike(Object.keys(load()), [
    'convertSync',
    'createJob',
    'createPreviewJob',
    'stepJobSync',
    'releaseJob'
  ])
})

test('the wasm addon matches the native build', { skip }, (t) => {
  const inputs = [
    ...fs
      .readdirSync(fixtures)
      .filter((n) => n.includes('.'))
      .map((n) => path.join(fixtures, n)),
    ...fs
      .readdirSync(hostile)
      .filter((n) => !n.startsWith('detect-'))
      .map((n) => path.join(hostile, n))
  ].sort()

  let binding = load()
  for (const file of inputs) {
    const label = path.basename(file)
    const input = fs.readFileSync(file)
    const from = path.extname(file).slice(1).toLowerCase()

    const expected = attempt(() => native.convertSync(input, from, 'pdf', converter.FONTS_DIR))
    const actual = attempt(() => binding.convertSync(input, from, 'pdf', '/fonts'))

    if (actual.err instanceof WebAssembly.RuntimeError) {
      t.fail(`${label} trapped: ${actual.err.message}`)
      binding = load()
    } else if (expected.err) {
      t.is(actual.err && actual.err.message, expected.err.message, `${label} fails the same way`)
    } else if (actual.err) {
      t.fail(`${label} threw ${actual.err.message}`)
    } else if (DIFFERS_ON_32_BIT.includes(label)) {
      t.is(actual.pdf.subarray(0, 5).toString(), '%PDF-', `${label} renders`)
    } else {
      t.ok(actual.pdf.equals(expected.pdf), `${label} is byte-identical`)
    }
  }
})

test('the wasm addon traps without a random source, and stays dead', { skip }, (t) => {
  const binding = load({})
  t.exception.all(() => binding.convertSync(markdown, 'md', 'pdf', '/fonts'), /unreachable/)
  t.exception.all(() => binding.convertSync(markdown, 'md', 'pdf', '/fonts'), /has crashed/)

  const pdf = Buffer.from(load().convertSync(markdown, 'md', 'pdf', '/fonts'))
  t.is(pdf.subarray(0, 5).toString(), '%PDF-', 'a fresh instance converts')
})

test('the wasm addon cannot see the host fonts directory', { skip }, (t) => {
  const binding = load()
  t.exception(() => binding.convertSync(markdown, 'md', 'pdf', converter.FONTS_DIR), /fonts/)

  const pdf = Buffer.from(binding.convertSync(markdown, 'md', 'pdf', '/fonts'))
  t.is(pdf.subarray(0, 5).toString(), '%PDF-', 'the instance survives the error')
})

function bigMarkdown() {
  const paragraphs = Array.from(
    { length: 20000 },
    (_, i) => `Paragraph ${i} with enough words to fill a line of body text in the document.\n`
  )
  return Buffer.from(paragraphs.join('\n'))
}

test('a wasm job returns after every step and matches convertSync', { skip }, (t) => {
  const binding = load()
  const big = bigMarkdown()
  const job = binding.createJob(big, 'md', 'pdf', '/fonts')
  let steps = 0
  let pdf = null
  while (pdf === null) {
    pdf = binding.stepJobSync(job)
    steps++
  }
  binding.releaseJob(job)
  t.ok(steps > 5, `${steps} steps`)
  t.ok(Buffer.from(pdf).equals(Buffer.from(binding.convertSync(big, 'md', 'pdf', '/fonts'))))
})

test('a wasm job released midway stops, and the instance stays usable', { skip }, (t) => {
  const binding = load()
  const job = binding.createJob(bigMarkdown(), 'md', 'pdf', '/fonts')
  t.is(binding.stepJobSync(job), null)
  t.is(binding.stepJobSync(job), null)
  binding.releaseJob(job)
  t.exception(() => binding.stepJobSync(job), /released/)

  const pdf = Buffer.from(binding.convertSync(markdown, 'md', 'pdf', '/fonts'))
  t.is(pdf.subarray(0, 5).toString(), '%PDF-', 'the instance converts afterwards')
})

function finish(binding, job) {
  while (true) {
    const output = binding.stepJobSync(job)
    if (output === null) continue
    binding.releaseJob(job)
    return Buffer.from(output)
  }
}

test('a wasm preview job draws the page the native build draws', { skip }, (t) => {
  const binding = load()
  const docx = fs.readFileSync(path.join(fixtures, 'chunked-no-cut.docx'))

  const png = finish(binding, binding.createPreviewJob(docx, 'docx', '/fonts', 1, 2, 0))
  const expected = finish(
    native,
    native.createPreviewJob(docx, 'docx', converter.FONTS_DIR, 1, 2, 0)
  )
  t.is(png.toString('latin1', 1, 4), 'PNG')
  t.ok(png.subarray(0, 33).equals(expected.subarray(0, 33)), 'the same header and size')

  const job = binding.createPreviewJob(docx, 'docx', '/fonts', 1000, 1, 0)
  t.exception(() => finish(binding, job), /out of range/)
  t.exception.all(() => binding.createPreviewJob(docx, 'docx', '/fonts', '1', 1, 0), /numbers/)
  t.exception.all(() => binding.createPreviewJob(docx, 'docx', '/fonts', 1, 1), /expects/)
  t.exception(() => binding.createPreviewJob(docx, 'docx', '/fonts', 1, 1, 7), /not known/)

  const raw = finish(binding, binding.createPreviewJob(docx, 'docx', '/fonts', 1, 2, 1))
  const size = raw.subarray(raw.length - 8)
  t.is(size.readUInt32LE(0), png.readUInt32BE(16), 'raw pixels carry the width')
  t.is(size.readUInt32LE(4), png.readUInt32BE(20), 'and the height')
  t.is(raw.length, size.readUInt32LE(0) * size.readUInt32LE(4) * 4 + 8)

  const again = finish(binding, binding.createPreviewJob(docx, 'docx', '/fonts', 1, 2, 0))
  t.ok(again.equals(png), 'the instance previews afterwards')
})

test('a wasm preview of hostile input draws or fails without a trap', { skip }, (t) => {
  const binding = load()
  const inputs = [
    ...fs
      .readdirSync(hostile)
      .filter((n) => !n.startsWith('detect-'))
      .map((n) => path.join(hostile, n)),
    path.join(__dirname, '..', 'bench', 'corpus', 'lo-framebackgrounds.odt')
  ].sort()

  for (const file of inputs) {
    const label = path.basename(file)
    const input = fs.readFileSync(file)
    const from = path.extname(file).slice(1).toLowerCase()
    for (const scale of [1, 0.1]) {
      let outcome
      try {
        outcome = finish(binding, binding.createPreviewJob(input, from, '/fonts', 0, scale, 0))
      } catch (err) {
        outcome = err
      }
      if (Buffer.isBuffer(outcome)) t.is(outcome.toString('latin1', 1, 4), 'PNG', label)
      else t.is(outcome.name, 'Error', `${label} at ${scale}: ${outcome.message}`)
    }
  }

  const png = finish(binding, binding.createPreviewJob(markdown, 'md', '/fonts', 0, 1, 0))
  t.is(png.toString('latin1', 1, 4), 'PNG', 'the instance previews afterwards')
})

function withPrebuild(fn) {
  const dir = path.join(__dirname, '..', 'prebuilds', 'wasi-wasm32')
  const file = path.join(dir, 'bare-x-to-pdf.wasm')
  const created = !fs.existsSync(path.dirname(dir))
  const previous = fs.existsSync(file) ? fs.readFileSync(file) : null
  fs.mkdirSync(dir, { recursive: true })
  fs.writeFileSync(file, bytes)
  try {
    return fn()
  } finally {
    if (created) fs.rmSync(path.dirname(dir), { recursive: true })
    else if (previous === null) fs.rmSync(file)
    else fs.writeFileSync(file, previous)
  }
}

function convertInWasm(abortOnTurn, ...flags) {
  const driver = path.join(__dirname, 'wasm', 'driver.js')
  const result = spawnSync(Bare.argv[0], [driver, String(abortOnTurn), ...flags])
  return JSON.parse(result.stdout.toString().trim().split('\n').pop())
}

test('convert on wasm rejects for an abort sent at any turn before it settles', { skip }, (t) => {
  withPrebuild(() => {
    for (let turn = 1; turn <= 20; turn++) {
      const result = convertInWasm(turn)
      if (!result.abortedBeforeSettled) {
        t.is(result.outcome, 'resolved', `turn ${turn}: aborting after it settled changes nothing`)
        t.is(result.header, '%PDF-')
        t.ok(turn > 2, `the conversion took ${turn - 1} turns`)
        return
      }
      t.is(result.outcome, 'rejected', `turn ${turn}: aborted before it settled`)
      t.is(result.name, 'AbortError')
    }
    t.fail('the conversion never settled')
  })
})

test('convert on wasm rejects with the RuntimeError of a step that traps', { skip }, (t) => {
  withPrebuild(() => {
    const result = convertInWasm(0, 'no-random')
    t.is(result.outcome, 'rejected')
    t.is(result.name, 'RuntimeError')
  })
})
