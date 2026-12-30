import type { TrashItem } from '../../models';
import type { TrashItemDto } from '../generated/models/trashItemDto';

/** The wire form's `null`s become absent fields. */
export function trashItemFromDto(item: TrashItemDto): TrashItem {
  return {
    id: item.id,
    name: item.name,
    isDirectory: item.isDirectory,
    ...(item.originalLocation == null ? {} : { originalLocation: { ...item.originalLocation } }),
    ...(item.deletedAt == null ? {} : { deletedAt: item.deletedAt }),
    ...(item.size == null ? {} : { size: item.size }),
  };
}
