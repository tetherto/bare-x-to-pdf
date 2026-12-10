const path = require('bare-path')
const lib = require('./bench/lib')

const wasm = { with: { host: 'wasi-wasm32', wasi: './bench/wasi.js' } }

require('./bench/run')(true, () =>
  lib
    ? { converter: require(lib, wasm), binding: require(path.join(lib, 'binding'), wasm).binding }
    : {
        converter: require('..', { with: { host: 'wasi-wasm32', wasi: './bench/wasi.js' } }),
        binding: require('../binding', { with: { host: 'wasi-wasm32', wasi: './bench/wasi.js' } })
          .binding
      }
)
