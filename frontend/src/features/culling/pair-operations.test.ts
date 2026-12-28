import { describe, expect, it, vi } from 'vitest';
import type { OperationsController } from '../operations/operations-controller';
import { photoEntry } from './culling-test-support';
import { withPairPartners } from './pair-operations';

describe('pair operations', () => {
  it('adds the hidden partner to what is trashed and copied', async () => {
    const jpg = photoEntry('a.jpg').location;
    const raw = photoEntry('a.cr3').location;
    const delegate = { trash: vi.fn(), copy: vi.fn() };
    const ops = withPairPartners(delegate as unknown as OperationsController, () => [jpg, raw]);
    await ops.trash([jpg]);
    await ops.copy([jpg], photoEntry('b', 'other').location);
    expect(delegate.trash).toHaveBeenCalledWith([jpg, raw], undefined);
    expect(delegate.copy).toHaveBeenCalledWith([jpg, raw], photoEntry('b', 'other').location);
  });
});
