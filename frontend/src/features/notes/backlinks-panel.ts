/**
 * The notes that link to the note on screen (task 0531), under it in the editor and the viewer.
 * Shows nothing for a file that is not a note in the notes folder.
 */
import m, { type FactoryComponent } from 'mithril';
import type { NotesClient } from '../../api/client/notes-client';
import { t } from '../../i18n';
import type { Location, NoteBacklinks } from '../../models';
import './notes.css';

export interface BacklinksPanelAttrs extends m.Attributes {
  readonly client: Pick<NotesClient, 'getNoteBacklinks'>;
  readonly location: Location;
  /** Changes when the note is saved, so the list is asked for again. */
  readonly version: string;
  readonly onOpen: (location: Location) => void;
  /** Told whether the host places the file in the notes folder. */
  readonly onMembership?: (inNotesFolder: boolean) => void;
  /** Renames or moves this note, updating the links to it. */
  readonly onRename: (location: Location, path: string) => void;
}

export const BacklinksPanel: FactoryComponent<BacklinksPanelAttrs> = () => {
  let loadedFor: string | undefined;
  let found: NoteBacklinks | undefined;

  function load(attrs: BacklinksPanelAttrs): void {
    const key = `${attrs.location.uri}\n${attrs.version}`;
    if (key === loadedFor) return;
    if (loadedFor?.split('\n')[0] !== attrs.location.uri) found = undefined;
    loadedFor = key;
    attrs.client.getNoteBacklinks(attrs.location).then(
      (result) => {
        if (loadedFor !== key) return;
        found = result;
        attrs.onMembership?.(result.path != null);
        m.redraw();
      },
      () => {
        // Notes not set up or their folder gone: there is no panel to show.
        if (loadedFor !== key) return;
        found = undefined;
        attrs.onMembership?.(false);
        m.redraw();
      },
    );
  }

  return {
    oninit: ({ attrs }) => load(attrs),
    onbeforeupdate: ({ attrs }) => {
      load(attrs);
      return true;
    },
    view: ({ attrs }) => {
      const path = found?.path;
      if (found === undefined || path == null) return undefined;
      return m('section.fm-notes-backlinks', { 'aria-label': t('notes', 'backlinks') }, [
        m('details', { open: found.backlinks.length > 0 }, [
          m('summary', `${t('notes', 'backlinks')} (${found.backlinks.length})`),
          found.backlinks.length === 0
            ? m('p.fm-notes-help', t('notes', 'backlinksNone'))
            : m(
                'ul',
                found.backlinks.map((link) =>
                  m('li', { key: `${link.path}:${link.line}` }, [
                    m(
                      'button.fm-notes-backlink',
                      {
                        type: 'button',
                        title: link.path,
                        onclick: () => attrs.onOpen(link.location),
                      },
                      link.title,
                    ),
                    m('span.fm-notes-backlink-line', link.snippet),
                  ]),
                ),
              ),
          found.truncated ? m('p.fm-notes-help', t('notes', 'backlinksTruncated')) : undefined,
        ]),
        m(
          'button.btn-flat.fm-notes-backlinks-rename',
          { type: 'button', onclick: () => attrs.onRename(attrs.location, path) },
          t('notes', 'renameAction'),
        ),
      ]);
    },
  };
};
