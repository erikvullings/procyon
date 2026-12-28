/** Which pictures the web view decodes itself (task 0502). The rest are drawn by the backend. */
export interface ImageDecodeSupport {
  readonly heic: boolean;
  readonly tiff: boolean;
  readonly avif: boolean;
}

/** Before the probe answers, and where it cannot run: nothing is assumed to be decodable. */
export const NO_IMAGE_DECODE_SUPPORT: ImageDecodeSupport = {
  heic: false,
  tiff: false,
  avif: false,
};

/** The smallest valid pictures of each format (written by macOS `sips`; the TIFF by hand). */
const SAMPLES: Readonly<Record<keyof ImageDecodeSupport, string>> = {
  heic:
    'data:image/heic;base64,' +
    'AAAAJGZ0eXBoZWljAAAAAG1pZjFNaVBybWlhZk1pSEJoZWljAAABhm1ldGEAAAAAAAAAIWhkbHIAAAAAAAAAAHBpY3' +
    'QAAAAAAAAAAAAAAAAAAAAAJGRpbmYAAAAcZHJlZgAAAAAAAAABAAAADHVybCAAAAABAAAADnBpdG0AAAAAAAEAAAAj' +
    'aWluZgAAAAAAAQAAABVpbmZlAgAAAAABAABodmMxAAAAAOZpcHJwAAAAxWlwY28AAAATY29scm5jbHgAAgACAAaAAA' +
    'AADGNsbGkAywBAAAAAFGlzcGUAAAAAAAAACAAAAAgAAAAJaXJvdAAAAAAQcGl4aQAAAAADCAgIAAAAcWh2Y0MBA3AA' +
    'AACwAAAAAAAe8AD8/fj4AAALA6AAAQAXQAEMAf//A3AAAAMAsAAAAwAAAwAecCShAAEAI0IBAQNwAAADALAAAAMAAA' +
    'MAHqAUIEHAmw7iHuRZVNwICBgCogABAAlEAcBhcshEU2QAAAAZaXBtYQAAAAAAAAABAAEGgQIDBYaEAAAAHmlsb2MA' +
    'AAAARAAAAQABAAAAAQAAAboAAAAaAAAAAW1kYXQAAAAAAAAAKgAAABYoAa+iREgDcNcLlYkegD5hQcFQEpWA',
  tiff:
    'data:image/tiff;base64,' +
    'SUkqAAgAAAAIAAABAwABAAAAAQAAAAEBAwABAAAAAQAAAAIBAwABAAAACAAAAAMBAwABAAAAAQAAAAYBAwABAAAAAQ' +
    'AAABEBBAABAAAAbgAAABYBAwABAAAAAQAAABcBBAABAAAAAQAAAAAAAACA',
  avif:
    'data:image/avif;base64,' +
    'AAAAIGZ0eXBhdmlmAAAAAE1pUHJhdmlmbWlhZm1pZjEAAAEhbWV0YQAAAAAAAAAhaGRscgAAAAAAAAAAcGljdAAAAA' +
    'AAAAAAAAAAAAAAAAAkZGluZgAAABxkcmVmAAAAAAAAAAEAAAAMdXJsIAAAAAEAAAAOcGl0bQAAAAAAAQAAACNpaW5m' +
    'AAAAAAABAAAAFWluZmUCAAAAAAEAAGF2MDEAAAAAgWlwcnAAAABgaXBjbwAAABNjb2xybmNseAACAAIABoAAAAAMY2' +
    'xsaQDLAEAAAAAUaXNwZQAAAAAAAAAIAAAACAAAAAlpcm90AAAAABBwaXhpAAAAAAMICAgAAAAMYXYxQ4EADAAAAAAZ' +
    'aXBtYQAAAAAAAAABAAEGgQIDBYaEAAAAHmlsb2MAAAAARAAAAQABAAAAAQAAAVEAAAAcAAAAAW1kYXQAAAAAAAAALB' +
    'IACgwAAAABF+f/wIEBA0IyChABkgAIIIIgBUg=',
};

/** A web view that neither decodes nor refuses in this time does not get to show the format. */
const PROBE_TIMEOUT_MS = 2000;

/** The part of `Image` the probe uses. */
export interface ProbeImage {
  onload: (() => void) | null;
  onerror: (() => void) | null;
  naturalWidth: number;
  src: string;
}

function decodes(sample: string, createImage: () => ProbeImage): Promise<boolean> {
  return new Promise((resolve) => {
    const image = createImage();
    const timer = setTimeout(() => resolve(false), PROBE_TIMEOUT_MS);
    const done = (result: boolean): void => {
      clearTimeout(timer);
      resolve(result);
    };
    image.onload = () => done(image.naturalWidth > 0);
    image.onerror = () => done(false);
    image.src = sample;
  });
}

/** Loads a tiny sample of each format to see whether it arrives as a picture. */
export async function detectImageDecodeSupport(
  createImage: () => ProbeImage = () => new Image() as unknown as ProbeImage,
): Promise<ImageDecodeSupport> {
  const [heic, tiff, avif] = await Promise.all(
    [SAMPLES.heic, SAMPLES.tiff, SAMPLES.avif].map((sample) => decodes(sample, createImage)),
  );
  return { heic: heic === true, tiff: tiff === true, avif: avif === true };
}
