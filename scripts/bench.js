const path = require('bare-path')
const lib = require('./bench/lib')

require('./bench/run')(false, () =>
  lib
    ? { converter: require(lib), binding: require(path.join(lib, 'binding')).binding }
    : { converter: require('..'), binding: require('../binding').binding }
)
