const path = require('bare-path')

const index = Bare.argv.indexOf('--lib')

module.exports =
  index === -1 ? path.join(__dirname, '..', '..') : path.resolve(Bare.argv[index + 1])
