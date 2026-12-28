import { toast as materialToast } from 'mithril-materialized';
import { describe, expect, it, vi } from 'vitest';
import { toast } from './toast';

vi.mock('mithril-materialized', () => ({ toast: vi.fn() }));

describe('toast', () => {
  it('shows its text as text, never as markup', () => {
    toast({ text: `<img src=x onerror="alert('1')"> & more`, className: 'c' });
    expect(materialToast).toHaveBeenCalledWith({
      html: '&lt;img src=x onerror=&quot;alert(&#39;1&#39;)&quot;&gt; &amp; more',
      className: 'c',
    });
  });

  it('is the only way the app reaches the library toast, which parses HTML', () => {
    const sources = import.meta.glob<string>(['../**/*.ts', '!../**/*.test.ts'], {
      query: '?raw',
      import: 'default',
      eager: true,
    });
    expect(Object.keys(sources).length).toBeGreaterThan(100);
    const direct = Object.entries(sources)
      .filter(([path]) => !path.endsWith('toast.ts') || path.endsWith('-toast.ts'))
      .filter(([, source]) =>
        /import\s*\{[^}]*\b(toast|Toast)\b[^}]*\}\s*from\s*'mithril-materialized'/.test(source),
      )
      .map(([path]) => path);
    expect(direct).toEqual([]);
  });
});
