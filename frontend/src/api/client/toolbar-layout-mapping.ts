import {
  readToolbarLayout,
  type SidebarEntry,
  TOOLBAR_LAYOUT_VERSION,
  type ToolbarLayout,
  type ToolbarLayoutItem,
} from '../../models/toolbar-layout';
import type { ToolbarLayoutDto } from '../generated/models/toolbarLayoutDto';
import type { ToolbarSidebarEntryDto } from '../generated/models/toolbarSidebarEntryDto';

type ToolbarLayoutItemDto = ToolbarLayoutDto['items'][number];

/** Wire layout to the frontend model, keeping only what the model accepts. */
export const toolbarLayoutFromDto = (dto: ToolbarLayoutDto): ToolbarLayout =>
  readToolbarLayout({
    version: TOOLBAR_LAYOUT_VERSION,
    items: dto.items,
    sidebar: dto.sidebar,
  }).layout;

const itemToDto = (item: ToolbarLayoutItem): ToolbarLayoutItemDto => {
  if (item.kind === 'action') {
    return { kind: 'action', actionId: item.actionId, labels: item.labels };
  }
  return item.kind === 'separator' ? { kind: 'separator' } : { kind: 'overflow' };
};

const sidebarToDto = (entry: SidebarEntry): ToolbarSidebarEntryDto => {
  if (entry.kind === 'separator') return { kind: 'separator' };
  return entry.kind === 'action'
    ? { kind: 'action', actionId: entry.actionId }
    : { kind: 'favourite', locationUri: entry.locationUri };
};

/** Frontend model to the wire layout. */
export const toolbarLayoutToDto = (layout: ToolbarLayout): ToolbarLayoutDto => ({
  items: layout.items.map(itemToDto),
  sidebar: layout.sidebar.map(sidebarToDto),
});
