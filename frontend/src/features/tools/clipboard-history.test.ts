import { describe, expect, it } from 'vitest';

import { createSessionHistory } from './clipboard-history';

describe('session clipboard history', () => {
  const text = (value: string) => ({ kind: 'text', text: value }) as const;

  it('keeps what was read, newest first and without repeats', () => {
    const history = createSessionHistory();
    for (const value of ['one', 'two', 'one']) history.record(text(value));

    expect(history.entries().map((entry) => entry.content)).toEqual([text('one'), text('two')]);

    history.clear();
    expect(history.entries()).toEqual([]);
  });
});
