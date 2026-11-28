import {
  readToolbarLayout,
  TOOLBAR_LAYOUT_VERSION,
  type ToolbarLayout,
} from '../../models/toolbar-layout';
import type { ToolbarLayoutDto } from '../generated/models/toolbarLayoutDto';

/** Wire layout to the frontend model, keeping only what the model accepts. */
export const toolbarLayoutFromDto = (dto: ToolbarLayoutDto): ToolbarLayout =>
  readToolbarLayout({ version: TOOLBAR_LAYOUT_VERSION, items: dto.items }).layout;

/** Frontend model to the wire layout. */
export const toolbarLayoutToDto = (layout: ToolbarLayout): ToolbarLayoutDto => ({
  items: layout.items.map((item) =>
    item.kind === 'separator'
      ? { kind: 'separator' }
      : { kind: 'action', actionId: item.actionId, labels: item.labels },
  ),
});
