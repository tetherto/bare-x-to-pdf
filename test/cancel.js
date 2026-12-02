const test = require('brittle')
const fs = require('bare-fs')
const path = require('bare-path')
const { AbortController } = require('bare-abort-controller')
const converter = require('..')
const { binding } = require('../binding')

const fixture = (name) => fs.readFileSync(path.join(__dirname, 'fixtures', name))
const docx = fixture('minimal-table-unicode.docx')
const skipNative = binding.convert === undefined

function longMarkdown() {
  const sections = []
  for (let i = 0; i < 30000; i++) {
    sections.push(`## Section ${i}\n\nLorem ipsum dolor sit amet, consectetur adipiscing elit.\n`)
  }
  return Buffer.from(sections.join('\n'))
}

function aborted(reason) {
  const controller = new AbortController()
  controller.abort(reason)
  return controller.signal
}

function countingSignal() {
  const listeners = new Set()
  return {
    aborted: false,
    reason: undefined,
    added: 0,
    removed: 0,
    addEventListener(type, fn) {
      this.added++
      listeners.add(fn)
    },
    removeEventListener(type, fn) {
      this.removed++
      listeners.delete(fn)
    },
    get listening() {
      return listeners.size
    }
  }
}

test('convert rejects with the reason of an already aborted signal', async (t) => {
  const reason = new Error('stop')
  try {
    await converter.convert(docx, { to: 'pdf', signal: aborted(reason) })
    t.fail('should have rejected')
  } catch (err) {
    t.is(err, reason)
  }
})

test('convertSync throws the reason of an already aborted signal', (t) => {
  const reason = new Error('stop')
  try {
    converter.convertSync(docx, { to: 'pdf', signal: aborted(reason) })
    t.fail('should have thrown')
  } catch (err) {
    t.is(err, reason)
  }
})

test('an aborted signal rejects with an AbortError when no reason is given', async (t) => {
  const controller = new AbortController()
  controller.abort()
  await t.exception(converter.convert(docx, { to: 'pdf', signal: controller.signal }), /abort/i)
})

test(
  'aborting right after starting rejects without converting',
  { skip: skipNative },
  async (t) => {
    const md = longMarkdown()

    let start = Date.now()
    await converter.convert(md, { from: 'md', to: 'pdf' })
    const full = Date.now() - start

    const controller = new AbortController()
    const reason = new Error('stop')
    start = Date.now()
    const pending = converter.convert(md, { from: 'md', to: 'pdf', signal: controller.signal })
    controller.abort(reason)
    try {
      await pending
      t.fail('should have rejected')
    } catch (err) {
      t.is(err, reason)
    }
    const cancelled = Date.now() - start
    t.ok(cancelled < full / 2, `cancelled in ${cancelled} ms, full conversion took ${full} ms`)
  }
)

test('aborting after the conversion finished changes nothing', async (t) => {
  const controller = new AbortController()
  const pdf = await converter.convert(docx, { to: 'pdf', signal: controller.signal })
  controller.abort()
  t.is(pdf.toString('latin1', 0, 5), '%PDF-')
})

test('a signal that never aborts produces the same pdf', async (t) => {
  const controller = new AbortController()
  const plain = await converter.convert(docx, { to: 'pdf' })
  const signalled = await converter.convert(docx, { to: 'pdf', signal: controller.signal })
  t.is(signalled.length, plain.length)
  const sync = converter.convertSync(docx, { to: 'pdf', signal: controller.signal })
  t.is(sync.length, plain.length)
})

test(
  'the abort listener is removed once the conversion settles',
  { skip: skipNative },
  async (t) => {
    const resolved = countingSignal()
    await converter.convert(docx, { to: 'pdf', signal: resolved })
    t.is(resolved.added, 1)
    t.is(resolved.listening, 0)

    const rejected = countingSignal()
    await t.exception(
      converter.convert(Buffer.from('PK\x03\x04garbage'), {
        from: 'docx',
        to: 'pdf',
        signal: rejected
      })
    )
    t.is(rejected.added, 1)
    t.is(rejected.listening, 0)
  }
)

test('a null signal is ignored', async (t) => {
  const pdf = await converter.convert(docx, { to: 'pdf', signal: null })
  t.is(pdf.toString('latin1', 0, 5), '%PDF-')
})

test('a signal that is not an AbortSignal is rejected', async (t) => {
  for (const signal of [true, 'abort', {}, { aborted: false }]) {
    await t.exception.all(converter.convert(docx, { to: 'pdf', signal }), TypeError)
    t.exception.all(() => converter.convertSync(docx, { to: 'pdf', signal }), TypeError)
  }
})

test('cancel rejects anything that is not a token from createCancel', { skip: skipNative }, (t) => {
  t.exception(() => binding.cancel({}), /createCancel/)
  t.exception(() => binding.cancel(), /createCancel/)
})

test('cancelling a token twice is harmless', { skip: skipNative }, async (t) => {
  const token = binding.createCancel()
  binding.cancel(token)
  binding.cancel(token)
  try {
    await binding.convert(docx, 'docx', 'pdf', converter.FONTS_DIR, token)
    t.fail('should have rejected')
  } catch (err) {
    t.is(err.code, 'CANCELLED')
  }
})
