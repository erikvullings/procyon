import { describe, expect, it } from 'vitest';
import { isPermissionMode, parsePermissionMode } from './agent-permission-mode';

describe('parsePermissionMode', () => {
  it('reads every mode, its spellings and default', () => {
    expect(parsePermissionMode('plan')).toBe('plan');
    expect(parsePermissionMode(' ASK ')).toBe('ask');
    expect(parsePermissionMode('edits')).toBe('acceptEdits');
    expect(parsePermissionMode('accept-edits')).toBe('acceptEdits');
    expect(parsePermissionMode('acceptEdits')).toBe('acceptEdits');
    expect(parsePermissionMode('auto')).toBe('auto');
    expect(parsePermissionMode('default')).toBeNull();
    expect(parsePermissionMode('yolo')).toBeUndefined();
    expect(parsePermissionMode('')).toBeUndefined();
  });

  it('recognises the stored mode values', () => {
    expect(isPermissionMode('acceptEdits')).toBe(true);
    expect(isPermissionMode('edits')).toBe(false);
  });
});
