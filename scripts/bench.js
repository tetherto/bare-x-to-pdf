const path = require('bare-path')
const lib = require('./bench/lib')

require('./bench/run')(false, () => ({
  converter: require(lib),
  binding: require(path.join(lib, 'binding')).binding
}))
