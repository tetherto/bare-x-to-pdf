require('./bench/run')(false, () => ({
  converter: require('..'),
  binding: require('../binding').binding
}))
