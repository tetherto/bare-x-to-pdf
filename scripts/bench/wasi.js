const fs = require('bare-fs')
const path = require('bare-path')
const crypto = require('bare-crypto')
const { MemoryDirectory } = require('bare-wasi/memory')
const lib = require('./lib')

const dir = fs.realpathSync(path.join(lib || path.join(__dirname, '..', '..'), 'fonts'))
const fonts = {}
for (const font of fs.readdirSync(dir)) fonts[font] = fs.readFileSync(path.join(dir, font))

module.exports = () => ({
  version: 'preview1',
  random: (b) => crypto.randomFillSync(b),
  preopens: { [dir]: new MemoryDirectory(fonts) }
})
