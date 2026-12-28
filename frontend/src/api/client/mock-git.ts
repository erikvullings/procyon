/** The mock's one git working tree, `mock:///Documents/Projects` (task 0526). */
import type {
  GitDiscardRequest,
  GitFileDiffRequest,
  GitFileDiffResult,
  GitFileHistoryResult,
  GitRepositoryResult,
  GitStagedResult,
  GitStageRequest,
  Location,
} from '../../models';
import type { MockContext } from './mock-context';

const ROOT = 'mock:///Documents/Projects';
const COPIES = 'mock:///.git-compare';

function inRepository(location: Location): boolean {
  return location.uri === ROOT || location.uri.startsWith(`${ROOT}/`);
}

function assertInRepository(location: Location): void {
  if (!inRepository(location)) throw new Error('not inside a git working tree');
}

function relativePath(location: Location): string {
  return decodeURIComponent(location.uri.slice(ROOT.length + 1));
}

export function mockGitRepository(location: Location): GitRepositoryResult {
  return inRepository(location)
    ? {
        repository: {
          branch: 'main',
          branches: ['main'],
          ahead: 0,
          behind: 0,
          hasUpstream: false,
        },
      }
    : {};
}

export function mockGitHistory(location: Location): GitFileHistoryResult {
  if (!inRepository(location) || location.uri === ROOT) return { commits: [] };
  const path = relativePath(location);
  return {
    commits: [
      {
        commitId: 'b'.repeat(40),
        shortId: 'bbbbbbb',
        authorName: 'Ada Lovelace',
        authorEmail: 'ada@example.com',
        committedAt: '2026-01-15T09:30:00Z',
        summary: 'Change the second line',
        path,
      },
      {
        commitId: 'a'.repeat(40),
        shortId: 'aaaaaaa',
        authorName: 'Ada Lovelace',
        authorEmail: 'ada@example.com',
        committedAt: '2026-01-02T10:00:00Z',
        summary: 'Add the file',
        path,
      },
    ],
  };
}

export function mockGitFileDiff(ctx: MockContext, request: GitFileDiffRequest): GitFileDiffResult {
  assertInRepository(request.location);
  const name = relativePath(request.location).split('/').pop() ?? '';
  const copy = (label: string, content: string) => {
    const uri = `${COPIES}/${label}/${encodeURIComponent(name)}`;
    ctx.fileContents.set(uri, new TextEncoder().encode(content));
    return { location: { ...request.location, uri }, name: `${label}: ${name}` };
  };
  const commit = request.commit;
  if (commit === undefined || commit === null) {
    return {
      left: copy('HEAD', 'first line\ncommitted line\n'),
      right: { location: request.location, name },
    };
  }
  const short = commit.commitId.slice(0, 7);
  return {
    left: copy(`${short}^`, 'first line\n'),
    right: copy(short, 'first line\ncommitted line\n'),
  };
}

export function mockGitStage(ctx: MockContext, request: GitStageRequest): void {
  for (const location of request.locations) {
    assertInRepository(location);
    if (request.staged) ctx.gitStaged.add(location.uri);
    else ctx.gitStaged.delete(location.uri);
  }
}

export function mockGitDiscard(ctx: MockContext, request: GitDiscardRequest): void {
  assertInRepository(request.location);
  ctx.gitStaged.delete(request.location.uri);
}

export function mockGitStaged(ctx: MockContext, location: Location): GitStagedResult {
  assertInRepository(location);
  return {
    root: { ...location, uri: ROOT },
    branch: 'main',
    files: [...ctx.gitStaged].sort().map((uri) => ({
      path: relativePath({ ...location, uri }),
      kind: 'modified' as const,
    })),
    headMessage: 'Change the second line',
  };
}
