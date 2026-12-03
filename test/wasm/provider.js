const fs = require('bare-fs')
const path = require('bare-path')
const crypto = require('bare-crypto')
const { MemoryDirectory } = require('bare-wasi/memory')

const dir = path.join(__dirname, '..', '..', 'fonts')
const fonts = {}
for (const font of fs.readdirSync(dir)) fonts[font] = fs.readFileSync(path.join(dir, font))

const random = Bare.argv[3] === 'no-random' ? {} : { random: (b) => crypto.randomFillSync(b) }

module.exports = () => ({
  version: 'preview1',
  ...random,
  preopens: { [dir]: new MemoryDirectory(fonts) }
})
