import { describe, expect, it } from 'vitest';
import { parseSkillInvocation } from './chat-slash';

describe('skill invocation in a message', () => {
  it('takes an invoked skill off the message', () => {
    expect(parseSkillInvocation('/release tidy up', ['release'])).toEqual({
      skill: 'release',
      text: 'tidy up',
    });
    expect(parseSkillInvocation('/release', ['release'])).toEqual({ skill: 'release', text: '' });
    expect(parseSkillInvocation('/other x', ['release'])).toEqual({ text: '/other x' });
  });
});
