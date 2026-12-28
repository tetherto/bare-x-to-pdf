const { binding } = require('./binding')

const FONTS_DIR = require.asset('./fonts')

const CONVERSIONS = {
  docx: ['pdf'],
  docm: ['pdf'],
  dotx: ['pdf'],
  dotm: ['pdf'],
  doc: ['pdf'],
  dot: ['pdf'],
  odt: ['pdf'],
  ott: ['pdf'],
  fodt: ['pdf'],
  ods: ['pdf'],
  ots: ['pdf'],
  fods: ['pdf'],
  odp: ['pdf'],
  otp: ['pdf'],
  fodp: ['pdf'],
  pptx: ['pdf'],
  xlsx: ['pdf'],
  xlsm: ['pdf'],
  xltx: ['pdf'],
  xltm: ['pdf'],
  xls: ['pdf'],
  xlt: ['pdf'],
  md: ['pdf'],
  markdown: ['pdf']
}

const ODF_MIMETYPES = [
  { format: 'odt', mimetype: 'application/vnd.oasis.opendocument.text' },
  { format: 'ods', mimetype: 'application/vnd.oasis.opendocument.spreadsheet' },
  { format: 'odp', mimetype: 'application/vnd.oasis.opendocument.presentation' }
]

const MIMETYPE_NAME = codes('mimetype')
const WORD_FOLDER = codes('word/')
const PPT_FOLDER = codes('ppt/')
const XL_FOLDER = codes('xl/')

const WORD_DOCUMENT = Buffer.from('WordDocument\0', 'utf16le')
const WORKBOOK = Buffer.from('Workbook\0', 'utf16le')
const BOOK = Buffer.from('Book\0', 'utf16le')

const COMPOUND_HEADER = 512
const COMPOUND_ENTRY = 128
const COMPOUND_HEADER_FAT_SECTORS = 109
const COMPOUND_LAST_SECTOR = 0xfffffffa

const PROCESSING_END = codes('?>')
const COMMENT_END = codes('-->')
const FLAT_XML_ROOT = /^<[A-Za-z_][\w.-]*:document[\s>]/
const FLAT_XML_KIND = /opendocument\.(spreadsheet|presentation)/

const MAX_ZIP_NAMES = 65536
const FLAT_XML_HEAD = 65536
const MAX_PAGE = 0xffffffff
const PREVIEW_FORMATS = ['png', 'rgba']
const PIXEL_SIZE_BYTES = 8

function codes(text) {
  return Array.from(text, (char) => char.charCodeAt(0))
}

function detect(input) {
  const bytes = view(toBytes(input))
  if (startsWith(bytes, [0x50, 0x4b, 0x03, 0x04])) return detectZip(bytes)
  if (startsWith(bytes, [0xd0, 0xcf, 0x11, 0xe0])) return detectCompound(bytes) || 'doc'
  return detectFlatXml(bytes)
}

function detectZip(bytes) {
  const names = { mimetype: -1, word: false, ppt: false, xl: false }
  if (!centralDirectory(bytes, names)) {
    names.mimetype = -1
    names.word = names.ppt = names.xl = false
    localHeaders(bytes, names)
  }
  if (names.mimetype >= 0) {
    const content = storedContent(bytes, names.mimetype)
    const odf = content && ODF_MIMETYPES.find((m) => content.startsWith(m.mimetype))
    if (odf) return odf.format
  }
  if (names.word) return 'docx'
  if (names.ppt) return 'pptx'
  if (names.xl) return 'xlsx'
  return null
}

function u16(bytes, pos) {
  return bytes[pos] | (bytes[pos + 1] << 8)
}

function u32(bytes, pos) {
  return (
    (bytes[pos] | (bytes[pos + 1] << 8) | (bytes[pos + 2] << 16) | (bytes[pos + 3] << 24)) >>> 0
  )
}

function hasPrefix(bytes, start, end, prefix) {
  if (end - start < prefix.length) return false
  for (let i = 1; i < prefix.length; i++) {
    if (bytes[start + i] !== prefix[i]) return false
  }
  return true
}

function noteName(bytes, start, length, offset, names) {
  const end = Math.min(start + length, bytes.length)
  switch (bytes[start]) {
    case 0x6d:
      if (names.mimetype < 0 && end - start === 8 && hasPrefix(bytes, start, end, MIMETYPE_NAME)) {
        names.mimetype = offset
      }
      break
    case 0x77:
      if (!names.word) names.word = hasPrefix(bytes, start, end, WORD_FOLDER)
      break
    case 0x70:
      if (!names.ppt) names.ppt = hasPrefix(bytes, start, end, PPT_FOLDER)
      break
    case 0x78:
      if (!names.xl) names.xl = hasPrefix(bytes, start, end, XL_FOLDER)
      break
  }
}

function centralDirectory(bytes, names) {
  const lowest = Math.max(0, bytes.length - 65557)
  for (let eocd = bytes.length - 22; eocd >= lowest; eocd--) {
    if (bytes[eocd] !== 0x50 || u32(bytes, eocd) !== 0x06054b50) continue
    const count = Math.min(u16(bytes, eocd + 10), MAX_ZIP_NAMES)
    let pos = u32(bytes, eocd + 16)
    for (let i = 0; i < count; i++) {
      if (pos + 46 > bytes.length || u32(bytes, pos) !== 0x02014b50) return false
      const nameLength = u16(bytes, pos + 28)
      noteName(bytes, pos + 46, nameLength, u32(bytes, pos + 42), names)
      pos += 46 + nameLength + u16(bytes, pos + 30) + u16(bytes, pos + 32)
    }
    return true
  }
  return false
}

function localHeaders(bytes, names) {
  let pos = 0
  for (let i = 0; i < MAX_ZIP_NAMES; i++) {
    if (pos + 30 > bytes.length || u32(bytes, pos) !== 0x04034b50) break
    const nameLength = u16(bytes, pos + 26)
    noteName(bytes, pos + 30, nameLength, pos, names)
    if (u16(bytes, pos + 6) & 0x08) break
    pos += 30 + nameLength + u16(bytes, pos + 28) + u32(bytes, pos + 18)
  }
}

function storedContent(bytes, offset) {
  if (offset + 30 > bytes.length || u32(bytes, offset) !== 0x04034b50) return null
  if (u16(bytes, offset + 8) !== 0) return null
  const size = Math.min(u32(bytes, offset + 18), 256)
  const start = offset + 30 + u16(bytes, offset + 26) + u16(bytes, offset + 28)
  return bytes.toString('latin1', start, Math.min(start + size, bytes.length))
}

function detectCompound(bytes) {
  return compoundDirectory(bytes) || compoundScan(bytes)
}

function compoundScan(bytes) {
  if (bytes.includes(WORD_DOCUMENT)) return 'doc'
  if (bytes.includes(WORKBOOK) || bytes.includes(BOOK)) return 'xls'
  return null
}

function compoundDirectory(bytes) {
  if (bytes.length < COMPOUND_HEADER) return null
  const shift = u16(bytes, 0x1e)
  if (shift !== 9 && shift !== 12) return null
  const size = 1 << shift
  const perSector = size >> 2
  const most = bytes.length >>> shift
  let workbook = false
  let sector = u32(bytes, 0x30)
  for (let visited = 0; sector <= COMPOUND_LAST_SECTOR; visited++) {
    const start = (sector + 1) * size
    if (visited > most || start + size > bytes.length) return null
    for (let entry = start; entry < start + size; entry += COMPOUND_ENTRY) {
      if (bytes[entry] === 0x57) {
        if (named(bytes, entry, WORD_DOCUMENT)) return 'doc'
        if (named(bytes, entry, WORKBOOK)) workbook = true
      } else if (bytes[entry] === 0x42 && named(bytes, entry, BOOK)) {
        workbook = true
      }
    }
    const table = Math.floor(sector / perSector)
    if (table >= COMPOUND_HEADER_FAT_SECTORS) return null
    const fat = u32(bytes, 0x4c + 4 * table)
    const next = (fat + 1) * size + 4 * (sector % perSector)
    if (fat > COMPOUND_LAST_SECTOR || next + 4 > bytes.length) return null
    sector = u32(bytes, next)
  }
  return workbook ? 'xls' : null
}

function named(bytes, entry, name) {
  for (let i = 1; i < name.length; i++) {
    if (bytes[entry + i] !== name[i]) return false
  }
  return true
}

function detectFlatXml(bytes) {
  const start = startsWith(bytes, [0xef, 0xbb, 0xbf]) ? 3 : 0
  const limit = Math.min(bytes.length, start + FLAT_XML_HEAD)
  let pos = start
  for (;;) {
    while (pos < limit && isSpace(bytes[pos])) pos++
    if (pos + 1 >= limit || bytes[pos] !== 0x3c) break
    if (bytes[pos + 1] === 0x3f) pos = skipPast(bytes, pos, limit, PROCESSING_END)
    else if (bytes[pos + 1] !== 0x21) break
    else if (pos + 3 < limit && bytes[pos + 2] === 0x2d && bytes[pos + 3] === 0x2d) {
      pos = skipPast(bytes, pos, limit, COMMENT_END)
    } else {
      pos = bytes.indexOf(0x3e, pos) + 1
      if (pos === 0 || pos > limit) pos = -1
    }
    if (pos < 0) return null
  }
  if (pos >= limit || bytes[pos] !== 0x3c) return null
  const close = bytes.indexOf(0x3e, pos)
  const end = close < 0 || close >= limit ? limit : close + 1
  const root = bytes.toString('latin1', pos, end)
  if (!FLAT_XML_ROOT.test(root)) return null
  const kind = FLAT_XML_KIND.exec(root)
  if (kind === null) return 'fodt'
  if (kind[1] === 'spreadsheet') return 'fods'
  return root.includes('opendocument.spreadsheet', kind.index) ? 'fods' : 'fodp'
}

function isSpace(code) {
  return code === 0x20 || (code >= 0x09 && code <= 0x0d) || code === 0xa0
}

function skipPast(bytes, pos, limit, terminator) {
  const last = terminator.length - 1
  for (let end = pos + last; end < limit; end++) {
    if (bytes[end] !== terminator[last]) continue
    let matched = 0
    while (matched < last && bytes[end - last + matched] === terminator[matched]) matched++
    if (matched === last) return end + 1
  }
  return -1
}

function startsWith(bytes, magic) {
  return bytes.length >= magic.length && magic.every((b, i) => bytes[i] === b)
}

function view(bytes) {
  return Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength)
}

function prepare(input, opts) {
  const bytes = toBytes(input)
  if (opts.to === undefined || opts.to === null) throw new TypeError('convert: opts.to is required')
  if (typeof opts.to !== 'string') throw new TypeError('convert: opts.to must be a string')
  const { from, fontsDir, signal } = source('convert', bytes, opts)

  const to = normalize(opts.to)
  if (!supports(from, to)) {
    throw new Error(`convert: ${from} to ${to} is not supported`)
  }

  return { args: [bytes, from, to, fontsDir], signal }
}

function preparePreview(input, opts) {
  const bytes = toBytes(input)
  const page = missing(opts.page) ? 0 : opts.page
  if (!Number.isInteger(page) || page < 0 || page > MAX_PAGE) {
    throw new TypeError('preview: opts.page must be a page index, 0 for the first page')
  }
  const scale = missing(opts.scale) ? 1 : opts.scale
  if (typeof scale !== 'number' || !Number.isFinite(scale) || scale <= 0) {
    throw new TypeError('preview: opts.scale must be a positive number')
  }
  const format = missing(opts.format) ? 'png' : opts.format
  if (!PREVIEW_FORMATS.includes(format)) {
    throw new TypeError("preview: opts.format must be 'png' or 'rgba'")
  }
  const { from, fontsDir, signal } = source('preview', bytes, opts)

  if (!Object.hasOwn(CONVERSIONS, from)) {
    throw new Error(`preview: ${from} is not supported`)
  }

  const args = [bytes, from, fontsDir, page, scale, PREVIEW_FORMATS.indexOf(format)]
  return { args, signal, raw: format === 'rgba' }
}

function image(output, raw) {
  if (!raw) return output
  const end = output.length - PIXEL_SIZE_BYTES
  return {
    width: output.readUInt32LE(end),
    height: output.readUInt32LE(end + 4),
    data: output.subarray(0, end)
  }
}

function source(name, bytes, opts) {
  if (!optional(opts.from)) throw new TypeError(`${name}: opts.from must be a string`)
  if (!optional(opts.fontsDir)) throw new TypeError(`${name}: opts.fontsDir must be a string`)
  if (opts.fontsDir && opts.fontsDir.includes('\0')) {
    throw new TypeError(`${name}: opts.fontsDir must not contain NUL characters`)
  }
  const signal = missing(opts.signal) ? null : opts.signal
  if (signal !== null && !isSignal(signal)) {
    throw new TypeError(`${name}: opts.signal must be an AbortSignal`)
  }

  const from = normalize(opts.from) || detect(bytes)
  if (!from) throw new Error(`${name}: could not detect the input format, pass opts.from`)

  return { from, fontsDir: opts.fontsDir || FONTS_DIR, signal }
}

function missing(value) {
  return value === undefined || value === null
}

function optional(value) {
  return missing(value) || typeof value === 'string'
}

function isSignal(value) {
  return typeof value === 'object' && 'aborted' in value
}

function throwIfAborted(signal) {
  if (signal === null || signal.aborted !== true) return
  if (signal.reason !== undefined) throw signal.reason
  const err = new Error('conversion cancelled')
  err.code = 'CANCELLED'
  throw err
}

function nextTurn() {
  return new Promise((resolve) => setImmediate(resolve))
}

async function run(job, signal) {
  let stepThrew = false
  try {
    while (true) {
      if (binding.stepJob === undefined) await nextTurn()
      throwIfAborted(signal)
      stepThrew = true
      const output =
        binding.stepJob === undefined ? binding.stepJobSync(job) : await binding.stepJob(job)
      stepThrew = false
      if (output !== null) {
        throwIfAborted(signal)
        return Buffer.from(output)
      }
    }
  } finally {
    if (!stepThrew) binding.releaseJob(job)
  }
}

function runSync(job, signal) {
  let stepThrew = false
  try {
    while (true) {
      stepThrew = true
      const output = binding.stepJobSync(job)
      stepThrew = false
      throwIfAborted(signal)
      if (output !== null) return Buffer.from(output)
    }
  } finally {
    if (!stepThrew) binding.releaseJob(job)
  }
}

async function convert(input, opts = {}) {
  const { args, signal } = prepare(input, opts)
  throwIfAborted(signal)
  return await run(binding.createJob(...args), signal)
}

function convertSync(input, opts = {}) {
  const { args, signal } = prepare(input, opts)
  if (signal === null) return Buffer.from(binding.convertSync(...args))
  throwIfAborted(signal)
  return runSync(binding.createJob(...args), signal)
}

async function preview(input, opts = {}) {
  const { args, signal, raw } = preparePreview(input, opts)
  throwIfAborted(signal)
  return image(await run(binding.createPreviewJob(...args), signal), raw)
}

function previewSync(input, opts = {}) {
  const { args, signal, raw } = preparePreview(input, opts)
  throwIfAborted(signal)
  return image(runSync(binding.createPreviewJob(...args), signal), raw)
}

function supports(from, to) {
  const targets = CONVERSIONS[normalize(from)]
  return Array.isArray(targets) && targets.includes(normalize(to))
}

function conversions() {
  return Object.entries(CONVERSIONS).flatMap(([from, tos]) => tos.map((to) => ({ from, to })))
}

function normalize(format) {
  if (typeof format !== 'string') return null
  return format.toLowerCase().replace(/^\./, '')
}

function toBytes(input) {
  if (input instanceof Uint8Array) return input
  if (input instanceof ArrayBuffer) return new Uint8Array(input)
  throw new TypeError('expected a Uint8Array or ArrayBuffer')
}

exports.convert = convert
exports.convertSync = convertSync
exports.preview = preview
exports.previewSync = previewSync
exports.detect = detect
exports.supports = supports
exports.conversions = conversions
exports.FONTS_DIR = FONTS_DIR
