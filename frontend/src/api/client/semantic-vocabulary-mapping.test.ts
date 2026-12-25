import { describe, expect, it } from 'vitest';

import type { SemanticVocabularyDto } from '../generated/models/semanticVocabularyDto';
import { semanticVocabularyFromDto } from './semantic-vocabulary-mapping';

const dto = {
  id: 'topics',
  name: 'Topics',
  concepts: [],
  workspaceIds: [],
  rootIds: [],
  reviewQueue: [],
  revision: 1,
} as SemanticVocabularyDto;

describe('semantic vocabulary DTO mapping', () => {
  it('defaults root extensions for older responses', () => {
    expect(semanticVocabularyFromDto(dto).extensions).toEqual({});
  });

  it('retains root extensions from current responses', () => {
    const extensions = { 'https://example.test/license': 'CC0' };
    const current = Object.assign({}, dto, { extensions });
    expect(semanticVocabularyFromDto(current).extensions).toEqual(extensions);
  });
});
