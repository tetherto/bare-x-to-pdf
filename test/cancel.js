const test = require('brittle')
const fs = require('bare-fs')
const path = require('bare-path')
const AbortController = require('bare-abort-controller')
const converter = require('..')
const { binding } = require('../binding')

const fixture = (name) => fs.readFileSync(path.join(__dirname, 'fixtures', name))
const docx = fixture('minimal-table-unicode.docx')

function bigMarkdown() {
  const paragraphs = Array.from(
    { length: 20000 },
    (_, i) => `Paragraph ${i} with enough words to fill a line of body text in the document.\n`
  )
  return Buffer.from(paragraphs.join('\n'))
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

function flipsAfter(reads) {
  let count = 0
  return {
    get reads() {
      return count
    },
    get aborted() {
      count++
      return count > reads
    }
  }
}

test('an already aborted signal rejects with its reason before converting', async (t) => {
  const controller = new AbortController()
  const reason = new Error('stop')
  controller.abort(reason)

  t.is(await rejection(converter.convert(docx, { to: 'pdf', signal: controller.signal })), reason)
  t.is(
    thrown(() => converter.convertSync(docx, { to: 'pdf', signal: controller.signal })),
    reason
  )
})

test('aborting right after starting rejects without converting', async (t) => {
  const md = bigMarkdown()

  let start = Date.now()
  await converter.convert(md, { from: 'md', to: 'pdf' })
  const full = Date.now() - start

  const controller = new AbortController()
  const reason = new Error('stop')
  start = Date.now()
  const pending = converter.convert(md, { from: 'md', to: 'pdf', signal: controller.signal })
  controller.abort(reason)
  t.is(await rejection(pending), reason)
  const cancelled = Date.now() - start
  t.ok(cancelled < full / 2, `cancelled in ${cancelled} ms, full conversion took ${full} ms`)
})

test('aborting stops a conversion that is running', async (t) => {
  const controller = new AbortController()
  const reason = new Error('stop')
  const pending = converter.convert(bigMarkdown(), {
    from: 'md',
    to: 'pdf',
    signal: controller.signal
  })
  setTimeout(() => controller.abort(reason), 100)
  t.is(await rejection(pending), reason)
})

test('aborting with no reason rejects with an AbortError', async (t) => {
  const controller = new AbortController()
  const pending = converter.convert(bigMarkdown(), {
    from: 'md',
    to: 'pdf',
    signal: controller.signal
  })
  setTimeout(() => controller.abort(), 100)
  const err = await rejection(pending)
  t.is(err.name, 'AbortError')
})

test('a signal that never aborts gives the same PDF', async (t) => {
  const signal = new AbortController().signal
  const pdf = await converter.convert(docx, { to: 'pdf', signal })
  t.ok(pdf.equals(await converter.convert(docx, { to: 'pdf' })))
  t.ok(converter.convertSync(docx, { to: 'pdf', signal }).equals(pdf))
})

test('aborting after the conversion finished changes nothing', async (t) => {
  const controller = new AbortController()
  const pdf = await converter.convert(docx, {
    to: 'pdf',
    signal: controller.signal
  })
  controller.abort()
  t.is(pdf.toString('latin1', 0, 5), '%PDF-')
})

test('convertSync checks the signal between steps', (t) => {
  const signal = flipsAfter(3)
  const err = thrown(() => converter.convertSync(bigMarkdown(), { from: 'md', to: 'pdf', signal }))
  t.is(err.code, 'CANCELLED')
  t.is(signal.reads, 4)
})

test('convert checks a signal that has no events between steps', async (t) => {
  let aborted = false
  setTimeout(() => (aborted = true), 100)
  const signal = {
    get aborted() {
      return aborted
    }
  }
  const err = await rejection(converter.convert(bigMarkdown(), { from: 'md', to: 'pdf', signal }))
  t.is(err.code, 'CANCELLED')
})

test('a null signal is ignored', async (t) => {
  const pdf = await converter.convert(docx, { to: 'pdf', signal: null })
  t.is(pdf.toString('latin1', 0, 5), '%PDF-')
})

test('a signal that is not an AbortSignal is rejected', async (t) => {
  for (const signal of [true, 'abort', {}]) {
    await t.exception.all(converter.convert(docx, { to: 'pdf', signal }), /opts.signal/)
    t.exception.all(() => converter.convertSync(docx, { to: 'pdf', signal }), /opts.signal/)
  }
})

test('a job returns after every step until the PDF is ready', async (t) => {
  const job = binding.createJob(bigMarkdown(), 'md', 'pdf', converter.FONTS_DIR)
  let steps = 0
  let pdf = null
  while (pdf === null) {
    pdf = await binding.stepJob(job)
    steps++
  }
  t.ok(steps > 5, `${steps} steps`)
  t.is(Buffer.from(pdf).toString('latin1', 0, 5), '%PDF-')
  await t.exception(binding.stepJob(job), /already finished/)
  binding.releaseJob(job)
})

test('a released job cannot step, even if released during a step', async (t) => {
  const job = binding.createJob(bigMarkdown(), 'md', 'pdf', converter.FONTS_DIR)
  const running = binding.stepJob(job)
  t.exception(() => binding.stepJobSync(job), /already running/)
  binding.releaseJob(job)
  t.is(await running, null)
  t.exception(() => binding.stepJob(job), /released/)
  t.exception(() => binding.stepJobSync(job), /released/)
  binding.releaseJob(job)
})

test('the job calls reject anything that is not a job', (t) => {
  t.exception.all(() => binding.stepJobSync({}), /expected a job/)
  t.exception.all(() => binding.releaseJob(Buffer.alloc(4)), /expected a job/)
  t.exception(
    () => binding.createJob(Buffer.from('%PDF'), 'pdf', 'pdf', converter.FONTS_DIR),
    /not supported/
  )
})

test(
  'convert rejects for an abort sent during any step before it settles',
  { skip: binding.stepJob === undefined },
  async (t) => {
    for (let read = 1; read <= 20; read++) {
      const controller = new AbortController()
      let reads = 0
      let settled = false
      let abortedBeforeSettled = false
      const signal = {
        get aborted() {
          if (++reads === read) {
            setImmediate(() => {
              abortedBeforeSettled = !settled
              controller.abort()
            })
          }
          return controller.signal.aborted
        },
        get reason() {
          return controller.signal.reason
        }
      }
      const pending = converter.convert(docx, { to: 'pdf', signal })
      pending.then(
        () => (settled = true),
        () => (settled = true)
      )
      const err = await rejection(pending)
      if (!abortedBeforeSettled) {
        t.is(err, null, `an abort after read ${read} came after it settled and changes nothing`)
        t.ok(read > 4, `the conversion checked the signal ${read - 1} times`)
        return
      }
      t.is(err && err.name, 'AbortError', `an abort during the step after read ${read} rejects`)
    }
    t.fail('the conversion never settled')
  }
)
