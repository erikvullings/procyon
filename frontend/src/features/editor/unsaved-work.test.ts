import { describe, expect, it, vi } from 'vitest';
import { addUnsavedSource, guardUnsavedWork } from './unsaved-work';

const unload = () => {
  const event = new Event('beforeunload', { cancelable: true });
  window.dispatchEvent(event);
  return event.defaultPrevented;
};

describe('unsaved work guard', () => {
  it('holds back an unload and tells the host once per change', () => {
    let dirty = false;
    const report = vi.fn();
    const guard = guardUnsavedWork(report);
    const remove = addUnsavedSource(() => dirty);
    guard.sync();
    expect(unload()).toBe(false);
    dirty = true;
    guard.sync();
    guard.sync();
    expect(unload()).toBe(true);
    remove();
    guard.sync();
    expect(report.mock.calls).toEqual([[false], [true], [false]]);
    expect(unload()).toBe(false);
    guard.dispose();
  });
});
