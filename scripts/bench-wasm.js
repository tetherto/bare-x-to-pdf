require('./bench/run')(true, () => ({
  converter: require('..', { with: { host: 'wasi-wasm32', wasi: './bench/wasi.js' } }),
  binding: require('../binding', { with: { host: 'wasi-wasm32', wasi: './bench/wasi.js' } }).binding
}))
