import m from 'mithril';
import { afterEach, describe, expect, it } from 'vitest';
import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import type { VocabularyConceptPassage } from '../../models';
import { filterByStance, hasVerdicts, StancePanel } from './stance';

function passage(stance?: 'promotes' | 'refutes'): VocabularyConceptPassage {
  return {
    confidence: 0.5,
    passage: {
      chunkId: stance ?? 'none',
      sourceId: 's',
      title: 't',
      sourcePosition: 0,
      sectionPath: [],
      provenance: '{}',
      excerpt: 'e',
    },
    ...(stance === undefined
      ? {}
      : {
          stance: {
            stance,
            confidence: 0.9,
            rationale: 'r',
            model: 'm',
            overruled: false,
          },
        }),
  };
}

afterEach(() => {
  m.mount(document.body, null);
});

describe('stance filtering', () => {
  it('shows only the chosen stance once something is verified', () => {
    const passages = [passage('promotes'), passage('refutes'), passage()];
    expect(filterByStance(passages, 'promotes')).toEqual([passages[0]]);
    expect(filterByStance(passages, 'unverified')).toEqual([passages[2]]);
    expect(filterByStance(passages, 'all')).toHaveLength(3);
  });

  it('hides nothing while nothing is verified', () => {
    expect(hasVerdicts([passage()])).toBe(false);
    expect(filterByStance([passage()], 'promotes')).toHaveLength(1);
  });
});

describe('mock stance verification', () => {
  it('carries verdicts on the passages and lets the person replace one', async () => {
    const client = new MockFileManagerClient({ latencyMs: 0 });
    const [vocabulary] = await client.listSemanticVocabularies();
    if (vocabulary === undefined) return;
    const request = {
      scope: {
        kind: 'entireLibrary' as const,
        label: 'Library',
        workspaceId: '00000000-0000-0000-0000-000000000000',
        enrolledRootIds: [],
        selectedFiles: [],
        semanticSourceIds: [],
      },
      vocabularyId: vocabulary.id,
    };
    await client.verifyConceptHits({ ...request, profileId: 'p' });
    const themes = (await client.analyzeVocabularyThemes(request)).themes;
    const concept = themes?.concepts.find((candidate) => candidate.passages.length > 0);
    const hit = concept?.passages[0];
    expect(hit?.stance).toBeDefined();
    const replaced = await client.overruleStance({
      scope: request.scope,
      vocabularyId: vocabulary.id,
      conceptUri: hit?.originalConceptUri ?? '',
      chunkHash: hit?.chunkHash ?? '',
      stance: 'refutes',
    });
    expect(replaced).toBe('refutes');
  });
});

describe('StancePanel', () => {
  it('says it is a reading aid and reports the finished run', async () => {
    const client = new MockFileManagerClient({ latencyMs: 0 });
    let verified = 0;
    m.mount(document.body, {
      view: () =>
        m(StancePanel, {
          client,
          scope: {
            kind: 'entireLibrary',
            label: 'Library',
            workspaceId: '00000000-0000-0000-0000-000000000000',
            enrolledRootIds: [],
            selectedFiles: [],
            semanticSourceIds: [],
          },
          vocabularyId: 'v',
          facets: [],
          busy: false,
          onVerified: () => {
            verified += 1;
          },
        }),
    });
    await new Promise((resolve) => setTimeout(resolve, 20));
    m.redraw.sync();
    expect(document.body.textContent).toContain('A reading aid, not a finding');
    expect(verified).toBe(0);
  });
});
