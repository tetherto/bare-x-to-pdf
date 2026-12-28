export type Format =
  | 'docx'
  | 'docm'
  | 'dotx'
  | 'dotm'
  | 'doc'
  | 'dot'
  | 'odt'
  | 'ott'
  | 'fodt'
  | 'ods'
  | 'ots'
  | 'fods'
  | 'odp'
  | 'otp'
  | 'fodp'
  | 'pptx'
  | 'xlsx'
  | 'xlsm'
  | 'xltx'
  | 'xltm'
  | 'xls'
  | 'xlt'
  | 'md'
  | 'markdown'

export interface ConvertOptions {
  to: Format | string
  from?: Format | string
  fontsDir?: string
  signal?: { readonly aborted: boolean; readonly reason?: unknown } | null
}

export function convert(input: Uint8Array | ArrayBuffer, opts: ConvertOptions): Promise<Buffer>

export function convertSync(input: Uint8Array | ArrayBuffer, opts: ConvertOptions): Buffer

export interface PreviewOptions {
  from?: Format | string
  fontsDir?: string
  page?: number
  scale?: number
  format?: 'png' | 'rgba' | null
  signal?: { readonly aborted: boolean; readonly reason?: unknown } | null
}

export interface Pixels {
  width: number
  height: number
  data: Buffer
}

export function preview(
  input: Uint8Array | ArrayBuffer,
  opts: PreviewOptions & { format: 'rgba' }
): Promise<Pixels>
export function preview(
  input: Uint8Array | ArrayBuffer,
  opts?: PreviewOptions & { format?: 'png' | null }
): Promise<Buffer>
export function preview(
  input: Uint8Array | ArrayBuffer,
  opts: PreviewOptions
): Promise<Buffer | Pixels>

export function previewSync(
  input: Uint8Array | ArrayBuffer,
  opts: PreviewOptions & { format: 'rgba' }
): Pixels
export function previewSync(
  input: Uint8Array | ArrayBuffer,
  opts?: PreviewOptions & { format?: 'png' | null }
): Buffer
export function previewSync(input: Uint8Array | ArrayBuffer, opts: PreviewOptions): Buffer | Pixels

export function detect(input: Uint8Array | ArrayBuffer): Format | null

export function supports(from: string, to: string): boolean

export function conversions(): Array<{ from: string; to: string }>

export const FONTS_DIR: string
