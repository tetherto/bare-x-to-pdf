exports.STAGES = ['create', 'read', 'emit', 'layout', 'export']

exports.LABELS = {
  create: 'create',
  read: 'read + fonts',
  emit: 'emit',
  layout: 'layout',
  export: 'export'
}

exports.NOTE =
  '"read + fonts" is the step that parses the input and loads the fonts. ' +
  'A document laid out in chunks exports each chunk inside "layout", and its "export" only merges them.'
