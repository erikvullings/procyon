/** Build Markdown page boundaries while ignoring embedded image data in the text budget. */
export async function indexMarkdownPages(
  read: (offset: number) => Promise<{ readonly data: readonly number[]; readonly eof: boolean }>,
  pageBytes: number,
): Promise<number[]> {
  const offsets = [0];
  let offset = 0;
  let lineOffset = 0;
  let pageTextBytes = 0;
  let lineLength = 0;
  let segments: Uint8Array[] = [];
  const decoder = new TextDecoder();
  const addLine = () => {
    const line = new Uint8Array(lineLength);
    let cursor = 0;
    for (const segment of segments) {
      line.set(segment, cursor);
      cursor += segment.length;
    }
    // Data URI characters are ASCII; their string length is also their UTF-8 byte length.
    const embeddedBytes = Array.from(
      decoder
        .decode(line)
        .matchAll(/data:image\/[a-z0-9.+-]+(?:;[a-z0-9=.+-]+)*,[a-z0-9+/=_%-]+/gi),
      (match) => match[0].length,
    ).reduce((sum, length) => sum + length, 0);
    const textBytes = lineLength - embeddedBytes;
    if (pageTextBytes > 0 && pageTextBytes + textBytes > pageBytes) {
      offsets.push(lineOffset);
      pageTextBytes = 0;
    }
    pageTextBytes += textBytes;
    lineOffset += lineLength;
    lineLength = 0;
    segments = [];
  };
  for (;;) {
    const chunk = await read(offset);
    const bytes = Uint8Array.from(chunk.data);
    let start = 0;
    for (let i = 0; i < bytes.length; i += 1) {
      if (bytes[i] !== 10) continue;
      const segment = bytes.subarray(start, i + 1);
      segments.push(segment);
      lineLength += segment.length;
      addLine();
      start = i + 1;
    }
    const remainder = bytes.subarray(start);
    if (remainder.length > 0) {
      segments.push(remainder);
      lineLength += remainder.length;
    }
    offset += bytes.length;
    if (chunk.eof || bytes.length === 0) break;
  }
  if (lineLength > 0) addLine();
  offsets.push(offset);
  return offsets;
}
