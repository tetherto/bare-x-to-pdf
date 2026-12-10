const fs = require('bare-fs')
const path = require('bare-path')
const { STAGES, LABELS, NOTE } = require('./bench/stages')

const METRICS = [
  ['convertSync', (entry) => entry.convertSync.median],
  ['convert', (entry) => entry.convert.median],
  ...STAGES.map((stage) => [LABELS[stage], (entry) => entry.stages[stage]]),
  ['detect', (entry) => entry.detectUs / 1000]
]

const positional = []
const flags = {}
const argv = Bare.argv.slice(2)
for (let i = 0; i < argv.length; i++) {
  if (!argv[i].startsWith('--')) positional.push(argv[i])
  else if (argv[i] === '--markdown') flags.markdown = true
  else flags[argv[i].slice(2)] = argv[++i]
}

function usage() {
  console.error(
    'usage: bare scripts/bench-compare.js <before.json> <after.json> [min-percent]\n' +
      '       bare scripts/bench-compare.js <directory of base-*.json and new-*.json> [min-percent] [--markdown] [--label <text>]'
  )
  Bare.exit(1)
}

function read(file) {
  return JSON.parse(fs.readFileSync(file))
}

function runsIn(dir, prefix) {
  return fs
    .readdirSync(dir)
    .filter((name) => name.startsWith(`${prefix}-`) && name.endsWith('.json'))
    .sort()
    .map((name) => read(path.join(dir, name)))
}

function lower(target, source, keys) {
  for (const key of keys) target[key] = Math.min(target[key], source[key])
}

function best(runs) {
  const [first, ...rest] = runs
  const files = new Map(first.files.map((entry) => [entry.file, entry]))
  const cold = new Map(first.cold.map((entry) => [entry.file, entry]))
  for (const run of rest) {
    for (const entry of run.files) {
      const known = files.get(entry.file)
      if (!known) continue
      lower(known.convertSync, entry.convertSync, ['median'])
      lower(known.convert, entry.convert, ['median'])
      lower(known, entry, ['detectUs'])
      lower(known.stages, entry.stages, STAGES)
    }
    for (const entry of run.cold) {
      const known = cold.get(entry.file)
      if (known) lower(known, entry, ['loadMs', 'firstMs'])
    }
  }
  return { ...first, runs: runs.length }
}

function load() {
  if (positional.length === 0) usage()
  if (fs.statSync(positional[0]).isDirectory()) {
    const before = runsIn(positional[0], 'base')
    const after = runsIn(positional[0], 'new')
    if (before.length === 0 || after.length === 0) usage()
    return { base: best(before), next: best(after), threshold: positional[1] }
  }
  if (positional.length < 2) usage()
  return {
    base: best([read(positional[0])]),
    next: best([read(positional[1])]),
    threshold: positional[2]
  }
}

const { base, next, threshold: thresholdArg } = load()
const threshold = Number(thresholdArg || 30)

const rows = []

function add(group, name, before, after) {
  const gain = before > 0 ? (1 - after / before) * 100 : 0
  rows.push({ group, name, before, after, gain })
}

function round(value) {
  return value >= 100 ? value.toFixed(0) : value >= 10 ? value.toFixed(1) : value.toFixed(3)
}

function sumBy(files, key, value) {
  const sums = {}
  for (const entry of files) sums[key(entry)] = (sums[key(entry)] || 0) + value(entry)
  return sums
}

const after = new Map(next.files.map((entry) => [entry.file, entry]))
const paired = base.files.filter((entry) => after.has(entry.file))

for (const [metric, value] of METRICS) {
  const before = sumBy(paired, () => 'all', value).all
  const now = sumBy(
    paired,
    () => 'all',
    (entry) => value(after.get(entry.file))
  ).all
  add('total', metric, before, now)
}

for (const [metric, value] of METRICS) {
  const before = sumBy(paired, (entry) => entry.format, value)
  const now = sumBy(
    paired,
    (entry) => entry.format,
    (entry) => value(after.get(entry.file))
  )
  for (const format of Object.keys(before).sort()) {
    add(`format ${metric}`, format, before[format], now[format])
  }
}

for (const entry of paired) {
  add(
    'file convertSync',
    entry.file,
    entry.convertSync.median,
    after.get(entry.file).convertSync.median
  )
}

const sameLibrary = (base.library || null) === (next.library || null)
const coldAfter = new Map(next.cold.map((entry) => [entry.file, entry]))
for (const entry of base.cold) {
  const now = coldAfter.get(entry.file)
  if (!now) continue
  if (sameLibrary) add('cold load', entry.file, entry.loadMs, now.loadMs)
  add('cold first conversion', entry.file, entry.firstMs, now.firstMs)
}

const gains = rows.map((row) => row.gain).sort((a, b) => a - b)
const below = rows.filter((row) => row.gain < threshold).length
const verdict = `${rows.length} timings, ${below} below ${threshold}%, worst ${gains[0].toFixed(1)}%, median ${gains[gains.length >> 1].toFixed(1)}%`

function group(name) {
  return rows.filter((row) => row.group === name)
}

function percent(row) {
  return row ? `${row.gain.toFixed(1)}%` : ''
}

function table(head, body) {
  return [
    `| ${head.join(' | ')} |`,
    `| ${head.map((_, i) => (i === 0 ? '---' : '---:')).join(' | ')} |`,
    ...body.map((cells) => `| ${cells.join(' | ')} |`),
    ''
  ]
}

function plain(row) {
  return [row.name, round(row.before), round(row.after), percent(row)]
}

function markdown() {
  const formats = group('format convertSync').map((row) => row.name)
  const perFormat = formats.map((format) => [
    format,
    ...METRICS.map(([metric]) =>
      percent(group(`format ${metric}`).find((row) => row.name === format))
    )
  ])
  const loads = group('cold load')
  const cold = group('cold first conversion').map((row, i) => [
    row.name,
    ...(sameLibrary ? [round(loads[i].before), round(loads[i].after), percent(loads[i])] : []),
    round(row.before),
    round(row.after),
    percent(row)
  ])
  const coldHead = [
    'File',
    ...(sameLibrary ? ['Load before', 'Load after', 'Faster by'] : []),
    'First before',
    'First after',
    'Faster by'
  ]
  const loadNote = sameLibrary
    ? []
    : ['Load times are left out: the two builds are loaded from different places.', '']
  return [
    `### Benchmark${flags.label ? `: ${flags.label}` : ''}`,
    '',
    `Best of ${base.runs} baseline and ${next.runs} current runs on ${next.host} with Bare ${next.bare}, ` +
      `${paired.length} files. ${verdict}.`,
    '',
    '#### All files, summed medians in ms',
    '',
    ...table(['Timing', 'Baseline', 'Current', 'Faster by'], group('total').map(plain)),
    '#### Faster by, per format',
    '',
    ...table(['Format', ...METRICS.map(([metric]) => metric)], perFormat),
    NOTE,
    '',
    '#### First conversion in a fresh process, ms',
    '',
    ...table(coldHead, cold),
    ...loadNote,
    '<details><summary>convertSync per file, ms</summary>',
    '',
    ...table(['File', 'Baseline', 'Current', 'Faster by'], group('file convertSync').map(plain)),
    '</details>'
  ].join('\n')
}

function text() {
  const lines = []
  let current = null
  for (const row of rows) {
    if (row.group !== current) {
      current = row.group
      lines.push(`\n${current} (ms before, after, % faster)`)
    }
    const flag = row.gain < threshold ? '  <' : ''
    lines.push(`${plain(row).join('\t')}${flag}`)
  }
  lines.push(`\n${base.host}: ${verdict}`)
  lines.push(NOTE)
  return lines.join('\n')
}

console.log(flags.markdown ? markdown() : text())
