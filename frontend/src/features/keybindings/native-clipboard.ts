export function preserveNativeClipboardShortcut(event: KeyboardEvent): void {
  if (
    (event.metaKey || event.ctrlKey) &&
    !event.altKey &&
    ['c', 'v', 'x'].includes(event.key.toLowerCase())
  ) {
    // Keep application-level file clipboard shortcuts from seeing text-editing keystrokes.
    event.stopPropagation();
  }
}
