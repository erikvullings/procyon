/**
 * What is on the person's clipboard (task 0567). It is the clipboard of the web view, never of a
 * server, and what is read stays in the tab: nothing is kept or logged.
 */
export type ClipboardContent =
  | { readonly kind: 'text'; readonly text: string }
  | { readonly kind: 'image'; readonly mime: string; readonly bytes: Uint8Array }
  | { readonly kind: 'files'; readonly names: readonly string[] };

type ClipboardReader = Partial<Pick<Clipboard, 'read' | 'readText'>>;

async function imageContent(blob: Blob, mime: string): Promise<ClipboardContent> {
  return { kind: 'image', mime, bytes: new Uint8Array(await blob.arrayBuffer()) };
}

/** The content of a paste event, which needs no permission in any host. */
export async function contentFromPaste(data: DataTransfer): Promise<ClipboardContent | undefined> {
  const files = Array.from(data.files);
  const [first] = files;
  const text = data.getData('text/plain');
  // Office programs add a picture of copied rich text; the text is what was meant.
  const richText = text !== '' && data.getData('text/html') !== '';
  if (files.length === 1 && first?.type.startsWith('image/') === true) {
    if (!richText) return imageContent(first, first.type);
  } else if (files.length > 0) {
    return { kind: 'files', names: files.map((file) => file.name) };
  }
  return text === '' ? undefined : { kind: 'text', text };
}

/**
 * Reads the clipboard: copied files the host can name, else text copied with formatting, else an
 * image, else text. Rejects when the host refuses; the person can then paste instead.
 */
export async function readClipboardContent(
  readFiles: (() => Promise<readonly string[]>) | undefined,
  clipboard: ClipboardReader | undefined = globalThis.navigator?.clipboard,
): Promise<ClipboardContent | undefined> {
  // Asked first: WebKit only allows it while the click that asked is still being handled.
  const items = clipboard?.read?.();
  items?.catch(() => undefined);
  const names = (await readFiles?.().catch(() => undefined)) ?? [];
  if (names.length > 0) return { kind: 'files', names };
  for (const item of (await items) ?? []) {
    const mime = item.types.find((type) => type.startsWith('image/'));
    const richText = item.types.includes('text/plain') && item.types.includes('text/html');
    if (mime !== undefined && !richText) return imageContent(await item.getType(mime), mime);
  }
  if (clipboard?.readText === undefined) throw new Error('The clipboard cannot be read here.');
  const text = await clipboard.readText();
  return text === '' ? undefined : { kind: 'text', text };
}
