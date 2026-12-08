import { unexpectedResponseError } from '../fetch-mutator';

/** The shape every generated (Orval) request function resolves to. */
interface GeneratedResponse {
  readonly status: number;
  readonly data: unknown;
}

/**
 * The request options a generated function takes, built from an optional `AbortSignal`:
 * `undefined` without one, `{ signal }` with one.
 */
export function init(signal: AbortSignal | undefined): RequestInit | undefined {
  return signal === undefined ? undefined : { signal };
}

/**
 * Awaits a generated request and returns its `data` when the response has the `expected` success
 * status. Non-2xx responses already throw an `ApiError` inside the fetch mutator; any other status
 * (a 2xx the endpoint does not document) throws the `unexpectedResponse` `ApiError` naming the
 * `operation`.
 *
 * This is the one place the HTTP adapter turns a generated response into a value, so every method
 * shares the same error semantics.
 */
export async function expectStatus<R extends GeneratedResponse, S extends R['status']>(
  operation: string,
  expected: S,
  request: Promise<R>,
): Promise<Extract<R, { readonly status: S }>['data']> {
  const response = await request;
  if (response.status !== expected) {
    throw unexpectedResponseError(operation, response.status);
  }
  return (response as Extract<R, { readonly status: S }>).data;
}
