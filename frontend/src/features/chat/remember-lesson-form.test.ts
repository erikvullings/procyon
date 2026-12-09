import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { RememberLessonForm } from './remember-lesson-form';

let root: HTMLDivElement;

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

function type(selector: string, value: string): void {
  const element = root.querySelector(selector) as HTMLInputElement | HTMLTextAreaElement;
  element.value = value;
  element.dispatchEvent(new Event('input'));
  m.redraw.sync();
}

const settle = async (): Promise<void> => {
  await new Promise((resolve) => setTimeout(resolve, 0));
  m.redraw.sync();
};

describe('RememberLessonForm', () => {
  it('sends only the written words and the named tool', async () => {
    const sent: [string, string | undefined][] = [];
    let closed = 0;
    m.mount(root, {
      view: () =>
        m(RememberLessonForm, {
          onSubmit: async (words, tool) => void sent.push([words, tool]),
          onClose: () => {
            closed += 1;
          },
        }),
    });
    m.redraw.sync();
    const save = root.querySelector('.fm-chat-remember-save') as HTMLButtonElement;
    expect(save.disabled).toBe(true);
    type('textarea', '  use the full path  ');
    type('.fm-chat-remember-tool', ' read_file ');
    (root.querySelector('form') as HTMLFormElement).dispatchEvent(new Event('submit'));
    await settle();
    expect(sent).toEqual([['use the full path', 'read_file']]);
    expect(closed).toBe(1);
  });

  it('omits an empty tool and shows a failure without closing', async () => {
    const sent: [string, string | undefined][] = [];
    let closed = 0;
    let fail = true;
    m.mount(root, {
      view: () =>
        m(RememberLessonForm, {
          onSubmit: async (words, tool) => {
            sent.push([words, tool]);
            if (fail) throw new Error('Learning is off');
          },
          onClose: () => {
            closed += 1;
          },
        }),
    });
    m.redraw.sync();
    type('textarea', 'be careful');
    (root.querySelector('form') as HTMLFormElement).dispatchEvent(new Event('submit'));
    await settle();
    expect(sent).toEqual([['be careful', undefined]]);
    expect(closed).toBe(0);
    expect(root.querySelector('[role=alert]')?.textContent).toBe('Learning is off');
    fail = false;
    (root.querySelector('form') as HTMLFormElement).dispatchEvent(new Event('submit'));
    await settle();
    expect(closed).toBe(1);
  });
});
