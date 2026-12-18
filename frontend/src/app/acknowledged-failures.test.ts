import { describe, expect, it } from 'vitest';
import { acknowledgeFailure, isFailureAcknowledged } from './acknowledged-failures';

function memoryStorage() {
  const data = new Map<string, string>();
  return {
    getItem: (key: string) => data.get(key) ?? null,
    setItem: (key: string, value: string) => void data.set(key, value),
  };
}

describe('acknowledged semantic failures', () => {
  it('hides a failure that was seen, but not one with more failed sources', () => {
    const storage = memoryStorage();
    expect(isFailureAcknowledged(storage, 'root:a', 2)).toBe(false);
    acknowledgeFailure(storage, 'root:a', 2);
    expect(isFailureAcknowledged(storage, 'root:a', 2)).toBe(true);
    expect(isFailureAcknowledged(storage, 'root:a', 1)).toBe(true);
    expect(isFailureAcknowledged(storage, 'root:a', 3)).toBe(false);
    expect(isFailureAcknowledged(storage, 'root:b', 2)).toBe(false);
  });

  it('tolerates corrupt storage', () => {
    const storage = { getItem: () => '{not json', setItem: () => undefined };
    expect(isFailureAcknowledged(storage, 'root:a', 1)).toBe(false);
  });
});
