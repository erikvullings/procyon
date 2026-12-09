import { describe, expect, it } from 'vitest';
import { MockTerminalClient } from './mock-terminal-client';

describe('MockTerminalClient assistant', () => {
  const ask = (request: string) =>
    new MockTerminalClient().assist({
      kind: 'ask',
      transcript: '',
      request,
      workingDirectory: 'file:///work',
    });

  it('answers a command request with the verdicts of a fixture, like the backend does', async () => {
    const listing = await ask('run: ls -la');
    expect(listing.runCommand).toBe('ls -la');
    expect(listing.runDetails?.assessment.readOnly).toBe(true);

    const wipe = await ask('run: rm -rf ~');
    expect(wipe.runDetails?.assessment.danger).toBe('home');
    expect(wipe.runDetails?.assessment.readOnly).toBe(false);
  });

  it('knows nothing about another command, so it asks', async () => {
    const other = await ask('run: make');
    expect(other.runDetails?.assessment).toMatchObject({ readOnly: false });
    expect(other.runDetails?.assessment.danger).toBeUndefined();
  });

  it('still answers anything else with its fixed text', async () => {
    expect((await ask('hello')).runCommand).toBeUndefined();
  });
});
