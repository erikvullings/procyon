import type { SemanticVocabulary } from '../../models';
import { labellingConfigOrDefault } from '../../models';
import type { SemanticVocabularyDto } from '../generated/models/semanticVocabularyDto';

/** Maps both current and older/partial vocabulary responses to the shared frontend model. */
export function semanticVocabularyFromDto(dto: SemanticVocabularyDto): SemanticVocabulary {
  return {
    ...dto,
    extensions: dto.extensions ?? {},
    labellingConfig: labellingConfigOrDefault(dto.labellingConfig),
  };
}
