const path = require('bare-path')
const lib = require('./bench/lib')

const wasm = { with: { host: 'wasi-wasm32', wasi: './bench/wasi.js' } }

require('./bench/run')(true, () => ({
  converter: require(lib, wasm),
  binding: require(path.join(lib, 'binding'), wasm).binding
}))
