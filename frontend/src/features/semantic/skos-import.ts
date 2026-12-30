import type { FileManagerClient } from '../../api/client/file-manager-client';
import type { EntrySummary, SemanticVocabulary } from '../../models';

/** Imports the selected SKOS JSON file as a semantic vocabulary. */
export const SKOS_IMPORT_ACTION_ID = 'client.importSkosFile';

/** Largest vocabulary file the import reads. */
export const MAX_SKOS_FILE_BYTES = 8 * 1024 * 1024;

/** The size the file API serves in one read. */
const READ_CHUNK_BYTES = 1024 * 1024;

/** The file types a vocabulary can be written in. */
export const SKOS_FILE_EXTENSIONS = ['json', 'jsonld', 'skos', 'ttl', 'nt', 'rdf'] as const;

/** Whether `entry` could be a SKOS vocabulary. */
export function isSkosCandidate(entry: EntrySummary): boolean {
  const extension = entry.name.split('.').pop()?.toLowerCase();
  return entry.kind === 'file' && SKOS_FILE_EXTENSIONS.some((known) => known === extension);
}

/** The text of a vocabulary file, read in the chunks the file API allows. */
export async function readSkosFile(
  client: FileManagerClient,
  entry: EntrySummary,
  signal?: AbortSignal,
): Promise<string> {
  const tooLarge = () =>
    new Error(`The file is larger than ${MAX_SKOS_FILE_BYTES / (1024 * 1024)} MiB.`);
  if ((entry.size ?? 0) > MAX_SKOS_FILE_BYTES) throw tooLarge();
  const chunks: Uint8Array[] = [];
  let length = 0;
  for (;;) {
    const { data } = await client.readFileRange(
      { location: entry.location, offset: length, length: READ_CHUNK_BYTES },
      signal,
    );
    chunks.push(Uint8Array.from(data));
    length += data.length;
    if (length > MAX_SKOS_FILE_BYTES) throw tooLarge();
    if (data.length < READ_CHUNK_BYTES) break;
  }
  const bytes = new Uint8Array(length);
  let offset = 0;
  for (const chunk of chunks) {
    bytes.set(chunk, offset);
    offset += chunk.length;
  }
  return new TextDecoder().decode(bytes);
}

/**
 * Reads `entry` and imports it, returning the new vocabulary, or nothing when the file holds
 * several concept schemes and the person has to choose.
 */
export async function importSkosFile(
  client: FileManagerClient,
  entry: EntrySummary,
): Promise<SemanticVocabulary | undefined> {
  const text = await readSkosFile(client, entry);
  const { schemes } = await client.inspectSemanticVocabulary(text);
  return schemes.length > 1 ? undefined : client.importSemanticVocabulary(text);
}
