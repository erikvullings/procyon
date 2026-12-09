import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { AgentLesson, AgentLessonStatus, AgentLessons } from '../../models';
import {
  type AgentLessonsClient,
  AgentLessonsPanel,
  lessonStatusActions,
  successRateText,
} from './agent-lessons-panel';

let root: HTMLDivElement;

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

function lesson(overrides: Partial<AgentLesson> = {}): AgentLesson {
  return {
    id: 'l1',
    path: 'lessons/l1.md',
    when: 'opening a relative path',
    do: 'use the full path',
    tool: 'read_file',
    status: 'proposed',
    source: 'recovery',
    created: '2026-12-01',
    uses: 4,
    successes: 3,
    ...overrides,
  };
}

interface Fake {
  readonly client: AgentLessonsClient;
  readonly calls: string[];
  lessons: AgentLesson[];
}

function fake(lessons: AgentLesson[], notesConfigured = true): Fake {
  const state: Fake = {
    lessons,
    calls: [],
    client: {
      listAgentLessons: async (): Promise<AgentLessons> => ({
        enabled: true,
        notesConfigured,
        lessons: structuredClone(state.lessons),
      }),
      setAgentLessonStatus: async (id: string, status: AgentLessonStatus) => {
        state.calls.push(`status ${id} ${status}`);
        const found = state.lessons.find((item) => item.id === id) ?? lesson();
        found.status = status;
        return found;
      },
      deleteAgentLesson: async (id: string) => {
        state.calls.push(`delete ${id}`);
        state.lessons = state.lessons.filter((item) => item.id !== id);
      },
    },
  };
  return state;
}

async function settle(): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve, 0));
  m.redraw.sync();
}

async function render(
  client: AgentLessonsClient,
  options: { learn?: boolean; onEdit?: (path: string) => void } = {},
): Promise<{ learn: boolean[]; auto: boolean[] }> {
  const changes = { learn: [] as boolean[], auto: [] as boolean[] };
  m.mount(root, {
    view: () =>
      m(AgentLessonsPanel, {
        client,
        learn: options.learn ?? true,
        autoActivate: false,
        onLearnChange: (value: boolean) => changes.learn.push(value),
        onAutoActivateChange: (value: boolean) => changes.auto.push(value),
        onEdit: options.onEdit,
      }),
  });
  await settle();
  return changes;
}

function button(row: Element, cls: string): HTMLButtonElement | null {
  return row.querySelector(`button.${cls}`);
}

describe('success rate', () => {
  it('is a dash before any use, else a percentage with counts', () => {
    expect(successRateText({ uses: 0, successes: 0 })).toBe('—');
    expect(successRateText({ uses: 4, successes: 3 })).toBe('75% (3/4)');
  });

  it('offers the status changes each status allows', () => {
    expect(lessonStatusActions('proposed')).toEqual(['active', 'retired']);
    expect(lessonStatusActions('active')).toEqual(['retired']);
    expect(lessonStatusActions('retired')).toEqual(['active']);
  });
});

describe('AgentLessonsPanel', () => {
  it('lists a lesson with when, do, tool, status, source and stats', async () => {
    await render(fake([lesson()]).client);
    const row = root.querySelector('.fm-lesson') as HTMLElement;
    expect(row.textContent).toContain('opening a relative path');
    expect(row.textContent).toContain('use the full path');
    expect(row.querySelector('.fm-lesson-tool')?.textContent).toBe('read_file');
    expect(row.querySelector('.fm-lesson-status')?.textContent).toBe('Proposed');
    expect(row.querySelector('.fm-lesson-source')?.textContent).toBe('Recovery');
    expect(row.querySelector('.fm-lesson-rate')?.textContent).toContain('75% (3/4)');
  });

  it('shows a dash for an unused lesson and an empty state without lessons', async () => {
    await render(fake([lesson({ uses: 0, successes: 0 })]).client);
    expect(root.querySelector('.fm-lesson-rate')?.textContent).toContain('—');
    m.mount(root, null);
    await render(fake([]).client);
    expect(root.querySelector('.fm-lessons-empty')?.textContent).toBe('No lessons yet.');
  });

  it('shows a notice when no notes folder is set', async () => {
    await render(fake([], false).client);
    expect(root.querySelector('.fm-lessons-no-notes')).not.toBeNull();
  });

  it('offers actions per status', async () => {
    await render(
      fake([
        lesson({ id: 'p', status: 'proposed' }),
        lesson({ id: 'a', status: 'active' }),
        lesson({ id: 'r', status: 'retired' }),
      ]).client,
    );
    const [proposed, active, retired] = [...root.querySelectorAll('.fm-lesson')];
    for (const [row, activate, retire] of [
      [proposed, true, true],
      [active, false, true],
      [retired, true, false],
    ] as const) {
      expect(row && button(row, 'fm-lesson-activate') !== null).toBe(activate);
      expect(row && button(row, 'fm-lesson-retire') !== null).toBe(retire);
    }
  });

  it('activates a lesson through the client and refreshes', async () => {
    const f = fake([lesson()]);
    await render(f.client);
    button(root, 'fm-lesson-activate')?.click();
    await settle();
    expect(f.calls).toEqual(['status l1 active']);
    expect(root.querySelector('.fm-lesson-status')?.textContent).toBe('Active');
    expect(button(root, 'fm-lesson-activate')).toBeNull();
  });

  it('opens the note for editing', async () => {
    const opened: string[] = [];
    await render(fake([lesson()]).client, { onEdit: (path) => opened.push(path) });
    button(root, 'fm-lesson-edit')?.click();
    expect(opened).toEqual(['lessons/l1.md']);
  });

  it('deletes only after confirmation, then refreshes', async () => {
    const f = fake([lesson()]);
    await render(f.client);
    button(root, 'fm-lesson-delete')?.click();
    m.redraw.sync();
    expect(f.calls).toEqual([]);
    button(root, 'fm-lesson-delete-cancel')?.click();
    m.redraw.sync();
    expect(button(root, 'fm-lesson-delete')).not.toBeNull();
    button(root, 'fm-lesson-delete')?.click();
    m.redraw.sync();
    button(root, 'fm-lesson-delete-confirm')?.click();
    await settle();
    expect(f.calls).toEqual(['delete l1']);
    expect(root.querySelector('.fm-lessons-empty')).not.toBeNull();
  });

  it('reports a failed action', async () => {
    const f = fake([lesson()]);
    f.client.setAgentLessonStatus = async () => {
      throw new Error('boom');
    };
    await render(f.client);
    button(root, 'fm-lesson-activate')?.click();
    await settle();
    expect(root.querySelector('.fm-lessons-error')?.textContent).toBe('boom');
  });

  it('disables automatic activation while learning is off, and reports toggles', async () => {
    const off = await render(fake([]).client, { learn: false });
    const auto = root.querySelector('.fm-agent-lessons-auto input') as HTMLInputElement;
    expect(auto.disabled).toBe(true);
    const learn = root.querySelector('.fm-agent-lessons-learn input') as HTMLInputElement;
    learn.click();
    expect(off.learn).toEqual([true]);
    m.mount(root, null);
    await render(fake([]).client, { learn: true });
    expect((root.querySelector('.fm-agent-lessons-auto input') as HTMLInputElement).disabled).toBe(
      false,
    );
  });
});
