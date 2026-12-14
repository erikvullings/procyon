import type { FileManagerClient } from '../../api/client/file-manager-client';
import type { EntrySummary, SemanticVocabulary } from '../../models';

/** Imports the selected SKOS JSON file as a semantic vocabulary. */
export const SKOS_IMPORT_ACTION_ID = 'client.importSkosFile';

/** Largest vocabulary file the import reads. */
export const MAX_SKOS_FILE_BYTES = 8 * 1024 * 1024;

/** The size the file API serves in one read. */
const READ_CHUNK_BYTES = 1024 * 1024;

/** Whether `entry` could be a SKOS vocabulary: a JSON (or JSON-LD) file. */
export function isSkosCandidate(entry: EntrySummary): boolean {
  return entry.kind === 'file' && /\.(json|jsonld|skos)$/i.test(entry.name);
}

/** The text of a vocabulary file, read in the chunks the file API allows. */
export async function readSkosFile(
  client: FileManagerClient,
  entry: EntrySummary,
  signal?: AbortSignal,
): Promise<string> {
  if ((entry.size ?? 0) > MAX_SKOS_FILE_BYTES) {
    throw new Error(`The file is larger than ${MAX_SKOS_FILE_BYTES / (1024 * 1024)} MiB.`);
  }
  const bytes: number[] = [];
  for (;;) {
    const chunk = await client.readFileRange(
      { location: entry.location, offset: bytes.length, length: READ_CHUNK_BYTES },
      signal,
    );
    for (const byte of chunk.data) bytes.push(byte);
    if (chunk.data.length < READ_CHUNK_BYTES || bytes.length > MAX_SKOS_FILE_BYTES) break;
  }
  return new TextDecoder().decode(Uint8Array.from(bytes));
}

/** Reads `entry` and imports it, returning the new vocabulary. */
export function importSkosFile(
  client: FileManagerClient,
  entry: EntrySummary,
): Promise<SemanticVocabulary> {
  return readSkosFile(client, entry).then((text) => client.importSemanticVocabulary(text));
}
