/** Events and contacts as cards (task 0520). */
import m from 'mithril';
import { t } from '../../../i18n';
import { formatDateTime } from '../../../i18n/format';
import type { CalendarDate, CalendarDocumentData, CalendarEvent, Contact } from './calendar-parser';

function when(date: CalendarDate): string {
  if (date.utc !== undefined) return formatDateTime(date.utc);
  return date.timeZone === undefined ? date.text : `${date.text} (${date.timeZone})`;
}

function facts(rows: readonly (readonly [string, string | undefined])[]): m.Children {
  return m(
    'dl.fm-document-facts',
    rows.map(([label, value]) =>
      value === undefined || value === ''
        ? undefined
        : [m('dt', label), m('dd.fm-document-lines', value)],
    ),
  );
}

function eventCard(event: CalendarEvent): m.Children {
  return m('section.fm-document-card', [
    m('h3', event.title || t('documentPreview', 'untitled')),
    facts([
      [t('documentPreview', 'eventStart'), event.start && when(event.start)],
      [t('documentPreview', 'eventEnd'), event.end && when(event.end)],
      [t('documentPreview', 'eventLocation'), event.location],
      [t('documentPreview', 'eventDescription'), event.description],
    ]),
  ]);
}

function contactCard(contact: Contact): m.Children {
  return m('section.fm-document-card', [
    m('h3', contact.name || t('documentPreview', 'untitled')),
    facts([
      [t('documentPreview', 'contactOrganisation'), contact.organisation],
      [t('documentPreview', 'contactPhone'), contact.phones.join('\n')],
      [t('documentPreview', 'contactEmail'), contact.emails.join('\n')],
    ]),
  ]);
}

export function renderCalendar(data: CalendarDocumentData): m.Children {
  return [
    data.events.length + data.contacts.length === 0
      ? m('p.fm-document-note', t('documentPreview', 'calendarEmpty'))
      : [data.events.map(eventCard), data.contacts.map(contactCard)],
    data.truncated ? m('p.fm-document-note', t('documentPreview', 'truncated')) : undefined,
  ];
}
