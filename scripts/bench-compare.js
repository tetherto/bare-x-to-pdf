const fs = require('bare-fs')

const [basePath, nextPath, thresholdArg] = Bare.argv.slice(2)
if (!basePath || !nextPath) {
  console.error('usage: bare scripts/bench-compare.js <before.json> <after.json> [min-percent]')
  Bare.exit(1)
}

const threshold = Number(thresholdArg || 30)
const base = JSON.parse(fs.readFileSync(basePath))
const next = JSON.parse(fs.readFileSync(nextPath))

const STAGES = ['create', 'read', 'emit', 'layout', 'export']

const METRICS = [
  ['convertSync', (entry) => entry.convertSync.median],
  ['convert', (entry) => entry.convert.median],
  ...STAGES.map((stage) => [stage, (entry) => entry.stages[stage]]),
  ['detect', (entry) => entry.detectUs / 1000]
]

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

const coldAfter = new Map(next.cold.map((entry) => [entry.file, entry]))
for (const entry of base.cold) {
  const now = coldAfter.get(entry.file)
  if (!now) continue
  add('cold load', entry.file, entry.loadMs, now.loadMs)
  add('cold first convertSync', entry.file, entry.firstMs, now.firstMs)
}

let group = null
let below = 0
for (const row of rows) {
  if (row.group !== group) {
    group = row.group
    console.log(`\n${group} (ms before, after, % faster)`)
  }
  const flag = row.gain < threshold ? '  <' : ''
  if (row.gain < threshold) below++
  console.log(
    `${row.name}\t${round(row.before)}\t${round(row.after)}\t${row.gain.toFixed(1)}%${flag}`
  )
}

const gains = rows.map((row) => row.gain).sort((a, b) => a - b)
console.log(
  `\n${base.host}: ${rows.length} timings, ${below} below ${threshold}%, worst ${gains[0].toFixed(1)}%, median ${gains[gains.length >> 1].toFixed(1)}%`
)
