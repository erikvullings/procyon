import type {
  EntrySummary,
  ImageColorHandling,
  ImageKeptField,
  ImageMetadataPolicy,
  ImageOutputFormat,
  ImageResizeMode,
  ImageTransform,
  ImageTurn,
  ImageUnalignedRotation,
} from '../../models';

/** Opens "Images: resize, convert, rotate…" for the selected pictures (task 0536). */
export const IMAGE_BATCH_ACTION_ID = 'client.transformImages';
/** Palette action of one saved preset: this prefix followed by its name. */
export const IMAGE_PRESET_ACTION_PREFIX = 'client.imagePreset:';

const EXTENSIONS: ReadonlySet<string> = new Set([
  'jpg',
  'jpeg',
  'png',
  'webp',
  'tif',
  'tiff',
  'bmp',
  'gif',
]);

const HEIC_EXTENSIONS: ReadonlySet<string> = new Set(['heic', 'heif']);

/** `heic`: whether the host can read HEIC (`RuntimeCapabilities.heicImages`). */
export function isTransformableImage(entry: EntrySummary, heic = false): boolean {
  if (entry.kind !== 'file') return false;
  const extension = (entry.extension ?? entry.name.split('.').pop() ?? '').toLowerCase();
  return EXTENSIONS.has(extension) || (heic && HEIC_EXTENSIONS.has(extension));
}

export interface ImageBatchForm {
  readonly turn: ImageTurn | 'none';
  readonly rotatePixels: boolean;
  /** For a JPEG whose pixels cannot be turned without loss. */
  readonly unaligned: ImageUnalignedRotation;
  readonly color: ImageColorHandling | 'auto';
  readonly resizeMode: ImageResizeMode | 'none';
  /** As typed. */
  readonly resizeValue: string;
  readonly onlyShrink: boolean;
  readonly format: ImageOutputFormat | 'same';
  readonly quality: number;
  readonly metadata: ImageMetadataPolicy;
  readonly keep: readonly ImageKeptField[];
  readonly suffix: string;
}

export const DEFAULT_FORM: ImageBatchForm = {
  turn: 'none',
  rotatePixels: false,
  unaligned: 'reencode',
  color: 'auto',
  resizeMode: 'none',
  resizeValue: '1600',
  onlyShrink: true,
  format: 'same',
  quality: 85,
  metadata: 'keep',
  keep: [],
  suffix: '-edited',
};

/** The built-in preset: small enough to mail and without the place it was taken. */
export const EMAIL_TRANSFORM: ImageTransform = {
  resize: { mode: 'longestSide', value: 1600, onlyShrink: true },
  format: 'jpeg',
  quality: 80,
  metadata: 'removeLocation',
  suffix: '-email',
};

const INVALID_SUFFIX = /[/\\:*?"<>|\p{Cc}]/u;

/** The request the form describes, or `undefined` while it is incomplete or changes nothing. */
export function transformOf(form: ImageBatchForm): ImageTransform | undefined {
  const value = Number(form.resizeValue);
  const resizes = form.resizeMode !== 'none';
  if (resizes && !(Number.isInteger(value) && value > 0)) return undefined;
  if (!(Number.isInteger(form.quality) && form.quality >= 1 && form.quality <= 100)) {
    return undefined;
  }
  if (form.suffix.length > 40 || INVALID_SUFFIX.test(form.suffix)) return undefined;
  const changes =
    resizes ||
    form.turn !== 'none' ||
    form.format !== 'same' ||
    form.color === 'srgb' ||
    form.metadata !== 'keep';
  if (!changes) return undefined;
  return {
    ...(form.turn === 'none' ? {} : { turn: form.turn }),
    ...(form.turn !== 'none' && form.rotatePixels
      ? { rotatePixels: true, unaligned: form.unaligned }
      : {}),
    ...(form.resizeMode === 'none'
      ? {}
      : { resize: { mode: form.resizeMode, value, onlyShrink: form.onlyShrink } }),
    ...(form.format === 'same' ? {} : { format: form.format }),
    ...(form.color === 'auto' ? {} : { color: form.color }),
    quality: form.quality,
    metadata: form.metadata,
    ...(form.metadata === 'strip' ? { keep: [...form.keep] } : {}),
    suffix: form.suffix,
  };
}

/** Shows a saved transform in the form. */
export function formFrom(transform: ImageTransform): ImageBatchForm {
  return {
    turn: transform.turn ?? 'none',
    rotatePixels: transform.rotatePixels ?? false,
    unaligned: transform.unaligned ?? 'reencode',
    color: transform.color ?? 'auto',
    resizeMode: transform.resize?.mode ?? 'none',
    resizeValue: String(transform.resize?.value ?? DEFAULT_FORM.resizeValue),
    onlyShrink: transform.resize?.onlyShrink ?? DEFAULT_FORM.onlyShrink,
    format: transform.format ?? 'same',
    quality: transform.quality,
    metadata: transform.metadata ?? 'keep',
    keep: transform.keep ?? [],
    suffix: transform.suffix ?? '',
  };
}
