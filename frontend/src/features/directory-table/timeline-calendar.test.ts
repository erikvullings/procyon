import m from 'mithril';
import { describe, expect, it, vi } from 'vitest';
import { monthOfBucketKey, monthWeeks, shiftMonth, timelineCalendar } from './timeline-calendar';

describe('timeline calendar helpers', () => {
  it('finds the month of each bucket key shape', () => {
    expect(monthOfBucketKey('2026-08-04')).toBe('2026-08');
    expect(monthOfBucketKey('2026-W08-03')).toBe('2026-08');
    expect(monthOfBucketKey('2026-08')).toBe('2026-08');
    expect(monthOfBucketKey('2026')).toBe('2026-01');
    expect(monthOfBucketKey('unknown')).toBeUndefined();
  });

  it('shifts across year boundaries', () => {
    expect(shiftMonth('2026-01', -1)).toBe('2025-12');
    expect(shiftMonth('2026-12', 1)).toBe('2027-01');
  });

  it('lays a month out in Monday-first weeks', () => {
    const weeks = monthWeeks('2026-08'); // 1 August 2026 is a Saturday
    expect(weeks[0]).toEqual([
      undefined,
      undefined,
      undefined,
      undefined,
      undefined,
      '2026-08-01',
      '2026-08-02',
    ]);
    expect(weeks.every((week) => week.length === 7)).toBe(true);
    expect(weeks.flat().filter((day) => day !== undefined)).toHaveLength(31);
  });
});

describe('timelineCalendar', () => {
  function render(onPick = vi.fn(), onMonthChange = vi.fn()) {
    const root = document.createElement('div');
    m.render(
      root,
      timelineCalendar({
        month: '2026-08',
        occupied: new Set(['2026-08-03', '2026-08-05']),
        isCurrent: (day) => day === '2026-08-05',
        onPick,
        onMonthChange,
      }),
    );
    return { root, onPick, onMonthChange };
  }

  it('makes only occupied days pickable and marks the current one', () => {
    const { root, onPick } = render();
    const days = [...root.querySelectorAll<HTMLButtonElement>('button.fm-timeline-day')];
    expect(days.map((d) => d.textContent)).toEqual(['3', '5']);
    expect(root.querySelector('[aria-current="true"]')?.textContent).toBe('5');
    days[0]?.click();
    expect(onPick).toHaveBeenCalledWith('2026-08-03');
  });

  it('pages months', () => {
    const { root, onMonthChange } = render();
    const [previous, next] = root.querySelectorAll<HTMLButtonElement>('.fm-timeline-step');
    previous?.click();
    next?.click();
    expect(onMonthChange).toHaveBeenNthCalledWith(1, '2026-07');
    expect(onMonthChange).toHaveBeenNthCalledWith(2, '2026-09');
  });
});
