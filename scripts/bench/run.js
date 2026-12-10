const fs = require('bare-fs')
const path = require('bare-path')
const hrtime = require('bare-hrtime')
const { spawnSync } = require('bare-subprocess')
const { STAGES, LABELS, NOTE } = require('./stages')

const root = path.join(__dirname, '..', '..')
const flags = parseFlags(Bare.argv.slice(2))
const rounds = Number(flags.rounds || 9)
const budgetMs = Number(flags.budget || 4000)
const coldRuns = Number(flags['cold-runs'] || 5)
const library = typeof flags.lib === 'string' ? ['--lib', flags.lib] : []

const COLD_FILES = [
  'bench/corpus/sdk-sample.docx',
  'bench/corpus/sdk-sample.doc',
  'bench/corpus/sdk-sample.odt',
  'bench/corpus/sdk-sample.fodt',
  'bench/corpus/sdk-sample.xlsx',
  'bench/corpus/sdk-sample.xls',
  'bench/corpus/odf-sdk-sample.ods',
  'bench/corpus/odf-sdk-sample.odp',
  'bench/corpus/sdk-sample.pptx',
  'bench/corpus/markdown-features.md'
]

function parseFlags(argv) {
  const out = {}
  for (let i = 0; i < argv.length; i++) {
    if (!argv[i].startsWith('--')) continue
    const name = argv[i].slice(2)
    const next = argv[i + 1]
    if (next === undefined || next.startsWith('--')) out[name] = true
    else out[name] = argv[++i]
  }
  return out
}

function now() {
  return Number(hrtime.bigint()) / 1e6
}

function timedLoad(load) {
  const start = now()
  const loaded = load()
  return { ...loaded, loadMs: now() - start }
}

function median(values) {
  const sorted = [...values].sort((a, b) => a - b)
  const mid = sorted.length >> 1
  return sorted.length % 2 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2
}

function summary(values) {
  return { median: median(values), min: Math.min(...values), runs: values.length }
}

function enough(values, started) {
  return values.length >= rounds || (values.length >= 3 && now() - started >= budgetMs)
}

function repeat(fn) {
  const values = []
  const started = now()
  while (!enough(values, started)) {
    const start = now()
    fn()
    values.push(now() - start)
  }
  return values
}

async function repeatAsync(fn) {
  const values = []
  const started = now()
  while (!enough(values, started)) {
    const start = now()
    await fn()
    values.push(now() - start)
  }
  return values
}

function bigMarkdown(paragraphs) {
  const lines = []
  for (let i = 0; i < paragraphs; i++) {
    if (i % 40 === 0) lines.push(`## Section ${i / 40 + 1}\n`)
    lines.push(
      `Paragraph ${i} with enough words to fill more than a single line of body text in the generated document, so that every paragraph wraps.\n`
    )
  }
  return Buffer.from(lines.join('\n'))
}

function inputs() {
  const list = []
  for (const dir of ['bench/corpus', 'test/fixtures']) {
    for (const name of fs.readdirSync(path.join(root, dir)).sort()) {
      if (!name.includes('.') || name.startsWith('.')) continue
      const file = `${dir}/${name}`
      const bytes = fs.readFileSync(path.join(root, file))
      list.push({ file, format: path.extname(name).slice(1), bytes })
    }
  }
  for (const paragraphs of [2000, 20000]) {
    const file = `generated/markdown-${paragraphs}-paragraphs.md`
    list.push({ file, format: 'md', bytes: bigMarkdown(paragraphs) })
  }
  return list.filter((input) => selected(input.file))
}

function selected(file) {
  if (typeof flags.filter !== 'string') return true
  return flags.filter.split(',').some((part) => file.includes(part))
}

function stagedRun(binding, converter, input) {
  const times = []
  let start = now()
  const job = binding.createJob(input.bytes, input.format, 'pdf', converter.FONTS_DIR)
  times.push(now() - start)
  try {
    for (;;) {
      start = now()
      const pdf = binding.stepJobSync(job)
      times.push(now() - start)
      if (pdf !== null) break
    }
  } finally {
    binding.releaseJob(job)
  }
  const last = times.length - 1
  const stages = {
    create: times[0],
    read: times[1],
    emit: times[2],
    layout: 0,
    export: times[last]
  }
  for (let i = 3; i < last; i++) stages.layout += times[i]
  return { steps: last, stages }
}

function measureDetect(converter, input) {
  const iterations = 200
  const start = now()
  for (let i = 0; i < iterations; i++) converter.detect(input.bytes)
  return ((now() - start) * 1000) / iterations
}

async function measure(loaded, input) {
  const { converter, binding } = loaded
  const opts = { from: input.format, to: 'pdf' }

  const first = now()
  const pdf = converter.convertSync(input.bytes, opts)
  const firstMs = now() - first

  const sync = repeat(() => converter.convertSync(input.bytes, opts))

  const staged = []
  repeat(() => staged.push(stagedRun(binding, converter, input)))
  const stages = {}
  for (const stage of STAGES) stages[stage] = median(staged.map((run) => run.stages[stage]))

  const asynchronous = await repeatAsync(() => converter.convert(input.bytes, opts))

  return {
    file: input.file,
    format: input.format,
    inputBytes: input.bytes.length,
    pdfBytes: pdf.length,
    steps: staged[0].steps,
    detectUs: measureDetect(converter, input),
    firstMs,
    convertSync: summary(sync),
    convert: summary(asynchronous),
    stages
  }
}

function cold(load, file) {
  const loaded = timedLoad(load)
  const input = {
    bytes: fs.readFileSync(path.join(root, file)),
    format: path.extname(file).slice(1)
  }
  const start = now()
  const { stages } = stagedRun(loaded.binding, loaded.converter, input)
  const firstMs = now() - start
  console.log(JSON.stringify({ file, loadMs: loaded.loadMs, firstMs, stages }))
}

function measureCold(file) {
  const runs = []
  for (let i = 0; i < coldRuns; i++) {
    const start = now()
    const result = spawnSync(Bare.argv[0], [Bare.argv[1], ...library, '--cold', file])
    const processMs = now() - start
    const line = result.stdout.toString().trim().split('\n').pop()
    runs.push({ ...JSON.parse(line), processMs })
  }
  const stages = {}
  for (const stage of STAGES) stages[stage] = median(runs.map((run) => run.stages[stage]))
  return {
    file,
    loadMs: median(runs.map((run) => run.loadMs)),
    firstMs: median(runs.map((run) => run.firstMs)),
    processMs: median(runs.map((run) => run.processMs)),
    stages
  }
}

function round(value) {
  return value >= 100 ? value.toFixed(0) : value >= 10 ? value.toFixed(1) : value.toFixed(2)
}

function report(result) {
  const formats = {}
  for (const entry of result.files) {
    const row = (formats[entry.format] ||= {
      files: 0,
      convertSync: 0,
      convert: 0,
      detectUs: 0,
      stages: {}
    })
    row.files++
    row.convertSync += entry.convertSync.median
    row.convert += entry.convert.median
    row.detectUs += entry.detectUs
    for (const stage of STAGES) row.stages[stage] = (row.stages[stage] || 0) + entry.stages[stage]
  }
  const names = STAGES.map((stage) => LABELS[stage])
  console.log(`host ${result.host}, bare ${result.bare}, ${result.files.length} files`)
  console.log('medians in ms, summed per format')
  console.log(NOTE)
  console.log(['format', 'files', 'convertSync', 'convert', ...names, 'detect µs'].join('\t'))
  for (const [format, row] of Object.entries(formats).sort()) {
    const cells = [
      format,
      row.files,
      round(row.convertSync),
      round(row.convert),
      ...STAGES.map((stage) => round(row.stages[stage])),
      round(row.detectUs)
    ]
    console.log(cells.join('\t'))
  }
  console.log('cold start in a fresh process, ms')
  console.log(['file', 'load', 'first conversion', ...names, 'whole process'].join('\t'))
  for (const entry of result.cold) {
    const cells = [
      entry.file,
      round(entry.loadMs),
      round(entry.firstMs),
      ...STAGES.map((stage) => round(entry.stages[stage])),
      round(entry.processMs)
    ]
    console.log(cells.join('\t'))
  }
}

async function main(wasm, load) {
  if (typeof flags.cold === 'string') return cold(load, flags.cold)

  const loaded = timedLoad(load)
  const result = {
    host: wasm ? 'wasi-wasm32' : `${Bare.platform}-${Bare.arch}`,
    bare: Bare.version,
    library: typeof flags.lib === 'string' ? flags.lib : null,
    rounds,
    loadMs: loaded.loadMs,
    files: [],
    cold: []
  }
  for (const input of inputs()) {
    result.files.push(await measure(loaded, input))
  }
  if (flags['no-cold'] !== true) {
    for (const file of COLD_FILES) {
      if (selected(file)) result.cold.push(measureCold(file))
    }
  }
  report(result)
  if (typeof flags.out === 'string') fs.writeFileSync(flags.out, JSON.stringify(result, null, 2))
}

module.exports = main
