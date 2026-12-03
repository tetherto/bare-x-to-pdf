const fs = require('bare-fs')
const path = require('bare-path')
const AbortController = require('bare-abort-controller')
const converter = require('bare-x-to-pdf', { with: { host: 'wasi-wasm32', wasi: './provider.js' } })

const docx = fs.readFileSync(path.join(__dirname, '..', 'fixtures', 'minimal-table-unicode.docx'))

async function main() {
  const controller = new AbortController()
  const abortOnTurn = Number(Bare.argv[2])
  let settled = false
  let abortedBeforeSettled = false

  const pending = converter.convert(docx, { to: 'pdf', signal: controller.signal })
  pending.then(
    () => (settled = true),
    () => (settled = true)
  )

  let turns = 0
  const tick = () => {
    if (++turns < abortOnTurn) return setImmediate(tick)
    abortedBeforeSettled = !settled
    controller.abort()
  }
  if (abortOnTurn > 0) setImmediate(tick)

  try {
    const pdf = await pending
    const header = pdf.toString('latin1', 0, 5)
    console.log(JSON.stringify({ outcome: 'resolved', header, abortedBeforeSettled }))
  } catch (err) {
    console.log(JSON.stringify({ outcome: 'rejected', name: err.name, abortedBeforeSettled }))
  }
}

main()
